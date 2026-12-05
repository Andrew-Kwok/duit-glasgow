use std::{
    net::{IpAddr, SocketAddr},
    str::FromStr,
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{
        SaltString,
        rand_core::{OsRng, RngCore},
    },
};
use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::{AppState, error::ApiError};

const MAX_PASSWORD_BYTES: usize = 1024;
const LOGIN_LIMIT: i32 = 5;
const ACCOUNT_RETRY_DELAY: Duration = Duration::from_secs(2);
pub(crate) const MAX_PASSWORD_CHECKS: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "app_role", rename_all = "lowercase")]
pub(crate) enum Role {
    Admin,
    User,
}

impl FromStr for Role {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "admin" => Ok(Self::Admin),
            "user" => Ok(Self::User),
            _ => bail!("role must be admin or user"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Permission {
    ReadLedger,
    WriteTransactions,
    CreateGroup,
    ManageParticipants,
    ManageGroups,
}

impl Role {
    fn allows(self, permission: Permission) -> bool {
        match permission {
            Permission::ReadLedger | Permission::WriteTransactions => true,
            Permission::CreateGroup | Permission::ManageParticipants | Permission::ManageGroups => {
                self == Self::Admin
            }
        }
    }
}

pub(crate) struct Identity {
    role: Role,
    token_hash: Vec<u8>,
}

impl Identity {
    pub(crate) fn require(&self, permission: Permission) -> Result<(), ApiError> {
        if self.role.allows(permission) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }
}

impl FromRequestParts<AppState> for Identity {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let header = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or(ApiError::Unauthorized)?;
        let (scheme, token) = header.split_once(' ').ok_or(ApiError::Unauthorized)?;
        if !scheme.eq_ignore_ascii_case("Bearer")
            || token.len() != 64
            || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(ApiError::Unauthorized);
        }
        let token_hash = digest(token);
        let role = sqlx::query_scalar(
            "SELECT a.role FROM auth.session s
             JOIN public.app_account a ON a.id = s.account_id
             WHERE s.token_hash = $1 AND s.expires_at > now()",
        )
        .bind(&token_hash)
        .fetch_optional(&state.pool)
        .await?
        .ok_or(ApiError::Unauthorized)?;
        Ok(Self { role, token_hash })
    }
}

#[derive(Debug)]
pub(crate) struct Username(String);

impl Username {
    pub(crate) fn parse(value: &str) -> Result<Self> {
        let value = value.trim();
        ensure!(
            (3..=64).contains(&value.len())
                && value
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte)),
            "username must start with a letter or number and contain 3–64 letters, numbers, dots, underscores, or hyphens"
        );
        Ok(Self(value.to_ascii_lowercase()))
    }
}

#[derive(Deserialize)]
pub(crate) struct Login {
    username: String,
    password: String,
}

#[derive(FromRow)]
struct Credential {
    account_id: Uuid,
    role: Role,
    password_hash: String,
}

#[derive(Serialize)]
pub(crate) struct Session {
    token: String,
    expires_at: DateTime<Utc>,
    role: Role,
}

#[derive(Serialize)]
pub(crate) struct CurrentSession {
    role: Role,
}

pub(crate) async fn current_session(identity: Identity) -> Json<CurrentSession> {
    Json(CurrentSession {
        role: identity.role,
    })
}

pub(crate) async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(login): Json<Login>,
) -> Result<Json<Session>, ApiError> {
    let username = Username::parse(&login.username).map_err(|_| ApiError::Unauthorized)?;
    if login.password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::Unauthorized);
    }
    let credential = sqlx::query_as::<_, Credential>(
        "SELECT c.account_id, a.role, c.password_hash
         FROM auth.credential c JOIN public.app_account a ON a.id = c.account_id
         WHERE c.username = $1",
    )
    .bind(username.0)
    .fetch_optional(&state.pool)
    .await?;

    let account_bucket = credential
        .as_ref()
        .map_or_else(|| "unknown".to_owned(), |row| row.account_id.to_string());
    let client_ip = client_ip(peer, &headers, state.trust_local_proxy);
    let client_bucket = format!("client/{client_ip}/{account_bucket}");
    let mut admission = state.pool.begin().await?;
    let client_attempts = record_attempt(&mut admission, &client_bucket, None).await?;
    if client_attempts.is_none_or(|count| count > LOGIN_LIMIT) {
        admission.commit().await?;
        return Err(ApiError::TooManyAttempts);
    }
    if record_attempt(&mut admission, &account_bucket, Some(ACCOUNT_RETRY_DELAY))
        .await?
        .is_none()
    {
        return Err(ApiError::AccountCoolingDown);
    }
    let password_check = state
        .password_checks
        .try_acquire_owned()
        .map_err(|_| ApiError::LoginBusy)?;
    admission.commit().await?;

    let fallback = state.dummy_hash;
    let credential = tokio::task::spawn_blocking(move || {
        let _password_check = password_check;
        let hash = credential
            .as_ref()
            .map_or(fallback.as_ref(), |row| row.password_hash.as_str());
        let parsed = PasswordHash::new(hash)?;
        match Argon2::default().verify_password(login.password.as_bytes(), &parsed) {
            Ok(()) => Ok(credential),
            Err(argon2::password_hash::Error::Password) => Ok(None),
            Err(error) => Err(error),
        }
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "password verification task failed");
        ApiError::Internal
    })?
    .map_err(|error| {
        tracing::error!(%error, "stored password hash verification failed");
        ApiError::Internal
    })?;
    let Some(credential) = credential else {
        return Err(ApiError::Unauthorized);
    };

    let token = generate_token().map_err(|error| {
        tracing::error!(%error, "could not generate session token");
        ApiError::Internal
    })?;
    let mut transaction = state.pool.begin().await?;
    // Lock the credential until issuance so a concurrent password reset can revoke the session.
    let expires_at = sqlx::query_scalar(
        "INSERT INTO auth.session (token_hash, account_id, expires_at)
         SELECT $1, account_id, now() + interval '7 days' FROM auth.credential
         WHERE account_id = $2 AND password_hash = $3 FOR SHARE
         RETURNING expires_at",
    )
    .bind(digest(&token))
    .bind(credential.account_id)
    .bind(credential.password_hash)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or(ApiError::Unauthorized)?;
    sqlx::query("DELETE FROM auth.login_attempt WHERE bucket = $1")
        .bind(client_bucket)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM auth.login_attempt WHERE bucket = $1")
        .bind(account_bucket)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(Json(Session {
        token,
        expires_at,
        role: credential.role,
    }))
}

pub(crate) fn client_ip(peer: SocketAddr, headers: &HeaderMap, trust_local_proxy: bool) -> IpAddr {
    let peer_ip = peer.ip().to_canonical();
    if trust_local_proxy && peer_ip.is_loopback() {
        headers
            .get("x-real-ip")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<IpAddr>().ok())
            .map_or(peer_ip, |ip| ip.to_canonical())
    } else {
        peer_ip
    }
}

async fn record_attempt(
    transaction: &mut Transaction<'_, Postgres>,
    bucket: &str,
    retry_delay: Option<Duration>,
) -> Result<Option<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO auth.login_attempt AS attempt (bucket, started_at, attempts)
         VALUES ($1, now(), 1)
         ON CONFLICT (bucket) DO UPDATE SET
            attempts = CASE WHEN attempt.started_at <= now() - interval '15 minutes'
                THEN 1 ELSE least(attempt.attempts + 1, $2 + 1) END,
            started_at = CASE WHEN attempt.started_at <= now() - interval '15 minutes'
                THEN now() ELSE attempt.started_at END,
            next_check_at = CASE
                WHEN attempt.started_at > now() - interval '15 minutes' AND attempt.attempts >= $2 - 1
                THEN now() + make_interval(secs => $3)
                ELSE NULL END
         WHERE attempt.started_at <= now() - interval '15 minutes'
            OR attempt.next_check_at IS NULL OR attempt.next_check_at <= now()
         RETURNING attempts",
    )
    .bind(bucket)
    .bind(LOGIN_LIMIT)
    .bind(retry_delay.map(|delay| delay.as_secs_f64()))
    .fetch_optional(&mut **transaction)
    .await
}

pub(crate) async fn prune_login_attempts(pool: PgPool) {
    let mut interval = tokio::time::interval(Duration::from_secs(900));
    loop {
        interval.tick().await;
        if let Err(error) = sqlx::query(
            "DELETE FROM auth.login_attempt WHERE started_at <= now() - interval '15 minutes'",
        )
        .execute(&pool)
        .await
        {
            tracing::warn!(%error, "could not delete expired login attempts");
        }
    }
}

pub(crate) async fn logout(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM auth.session WHERE token_hash = $1")
        .bind(identity.token_hash)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn set_password(
    pool: &PgPool,
    role: Role,
    username: &Username,
    password: String,
) -> Result<()> {
    ensure!(
        password.chars().count() >= 15 && password.len() <= MAX_PASSWORD_BYTES,
        "password must be at least 15 characters and no more than 1024 bytes"
    );
    let hash = tokio::task::spawn_blocking(move || hash_password(&password)).await??;
    let mut transaction = pool.begin().await?;
    let existing = sqlx::query_as::<_, (Uuid, Role)>(
        "SELECT c.account_id, a.role FROM auth.credential c
         JOIN public.app_account a ON a.id = c.account_id
         WHERE c.username = $1 FOR UPDATE OF c",
    )
    .bind(&username.0)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some((account_id, current_role)) = existing {
        ensure!(
            role == current_role,
            "this username already belongs to a different role"
        );
        sqlx::query("UPDATE auth.credential SET password_hash = $1, updated_at = now() WHERE account_id = $2")
            .bind(hash)
            .bind(account_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM auth.session WHERE account_id = $1")
            .bind(account_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM auth.login_attempt WHERE bucket LIKE $1")
            .bind(format!("client/%/{account_id}"))
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM auth.login_attempt WHERE bucket = $1")
            .bind(account_id.to_string())
            .execute(&mut *transaction)
            .await?;
    } else {
        let account_id = Uuid::new_v4();
        sqlx::query("INSERT INTO public.app_account (id, role) VALUES ($1, $2)")
            .bind(account_id)
            .bind(role)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "INSERT INTO auth.credential (account_id, username, password_hash) VALUES ($1, $2, $3)",
        )
        .bind(account_id)
        .bind(&username.0)
        .bind(hash)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

pub(crate) fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

pub(crate) fn generate_token() -> Result<String> {
    let mut bytes = [0; 32];
    OsRng.try_fill_bytes(&mut bytes)?;
    Ok(hex::encode(bytes))
}

fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}
