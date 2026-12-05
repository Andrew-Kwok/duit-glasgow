mod auth;
mod error;
mod ledger;

#[cfg(test)]
mod tests;

use std::{env, net::SocketAddr, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use axum::{
    Router,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::Response,
    routing::{get, post},
};
use sqlx::{
    PgPool,
    migrate::Migrator,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tokio::{net::TcpListener, sync::Semaphore};
use tracing_subscriber::EnvFilter;

static MIGRATOR: Migrator = sqlx::migrate!("../migrations");

#[derive(Clone)]
struct AppState {
    pool: PgPool,
    dummy_hash: Arc<str>,
    password_checks: Arc<Semaphore>,
    trust_local_proxy: bool,
}

impl AppState {
    fn new(pool: PgPool, trust_local_proxy: bool) -> Result<Self> {
        let dummy_hash = auth::hash_password(&auth::generate_token()?)?;
        Ok(Self {
            pool,
            dummy_hash: dummy_hash.into(),
            password_checks: Arc::new(Semaphore::new(auth::MAX_PASSWORD_CHECKS)),
            trust_local_proxy,
        })
    }
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/session", get(auth::current_session))
        .route(
            "/api/groups",
            get(ledger::list_groups).post(ledger::create_group),
        )
        .route(
            "/api/groups/{group_id}/participants",
            get(ledger::list_participants).post(ledger::add_participant),
        )
        .route("/api/groups/{group_id}/expenses", post(ledger::add_expense))
        .route(
            "/api/groups/{group_id}/expenses/{transaction_id}",
            get(ledger::expense_details).delete(ledger::delete_expense),
        )
        .route(
            "/api/groups/{group_id}/transfers",
            post(ledger::add_transfer),
        )
        .route(
            "/api/groups/{group_id}/transfers/{transaction_id}",
            axum::routing::delete(ledger::delete_transfer),
        )
        .route(
            "/api/groups/{group_id}",
            axum::routing::delete(ledger::delete_group),
        )
        .route(
            "/api/groups/{group_id}/archive",
            post(ledger::archive_group).delete(ledger::unarchive_group),
        )
        .route(
            "/api/groups/{group_id}/transactions",
            get(ledger::group_transactions),
        )
        .route(
            "/api/groups/{group_id}/spending",
            get(ledger::group_spending),
        )
        .route(
            "/api/groups/{group_id}/currency-preferences",
            get(ledger::currency_preferences),
        )
        .route(
            "/api/groups/{group_id}/balances",
            get(ledger::group_balances),
        )
        .route("/api/currencies", get(ledger::list_currencies))
        .layer(middleware::map_response(no_store))
        .with_state(state)
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn health(State(state): State<AppState>) -> StatusCode {
    match state.pool.acquire().await {
        Ok(_) => StatusCode::NO_CONTENT,
        Err(error) => {
            tracing::warn!(%error, "database health check failed");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

async fn connect_pool(options: PgConnectOptions) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(8)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET search_path TO public")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
        .context("could not connect to the ledger database")
}

async fn connect_from_env() -> Result<PgPool> {
    let url = env::var("DATABASE_URL").context("set DATABASE_URL to the ledger database")?;
    connect_pool(url.parse().context("invalid ledger database URL")?).await
}

fn parse_bind_address(value: &str) -> Result<SocketAddr> {
    let address: SocketAddr = value
        .parse()
        .context("BIND_ADDR must be an IP address and port")?;
    ensure!(
        address.ip().is_loopback(),
        "BIND_ADDR must use a loopback address"
    );
    Ok(address)
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("migrate") if args.next().is_none() => {
            MIGRATOR.run(&connect_from_env().await?).await?;
            tracing::info!("ledger migrations applied");
        }
        Some("set-password") => {
            let (Some(role), Some(username), None) = (args.next(), args.next(), args.next()) else {
                bail!("usage: duit-glasgow-api set-password <admin|user> <username>");
            };
            let role = role.parse()?;
            let username = auth::Username::parse(&username)?;
            let password = rpassword::prompt_password("New password: ")?;
            let confirmation = rpassword::prompt_password("Repeat password: ")?;
            if password != confirmation {
                bail!("passwords do not match");
            }
            auth::set_password(&connect_from_env().await?, role, &username, password).await?;
            tracing::info!("password saved and existing sessions revoked");
        }
        Some("--help" | "-h") => {
            println!(
                "Usage: duit-glasgow-api [serve|migrate|set-password <admin|user> <username>]"
            );
        }
        None | Some("serve") if args.next().is_none() => {
            let bind_address = parse_bind_address(
                &env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into()),
            )?;
            let trust_local_proxy = env::var("TRUST_LOCAL_PROXY").is_ok_and(|value| value == "1");
            let listener = TcpListener::bind(bind_address).await?;
            let pool = connect_from_env().await?;
            let app = router(AppState::new(pool.clone(), trust_local_proxy)?);
            let login_attempt_cleanup = tokio::spawn(auth::prune_login_attempts(pool));
            tracing::info!(address = %listener.local_addr()?, "Duit Glasgow API listening");
            let result = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async {
                if let Err(error) = tokio::signal::ctrl_c().await {
                    tracing::error!(%error, "could not listen for shutdown");
                }
            })
            .await;
            login_attempt_cleanup.abort();
            result?;
        }
        _ => bail!("use --help to see available commands"),
    }
    Ok(())
}
