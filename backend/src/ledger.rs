use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, Transaction, types::BigDecimal};
use uuid::Uuid;

use crate::{
    AppState,
    auth::{Identity, Permission},
    error::ApiError,
};

const SHARE_SCALE: u32 = 8;
const SHARE_UNITS: i64 = 100_000_000;

#[derive(FromRow, Serialize)]
pub(crate) struct Group {
    id: Uuid,
    name: String,
    archived_at: Option<DateTime<Utc>>,
    all_settled: bool,
}

#[derive(FromRow, Serialize)]
pub(crate) struct Participant {
    id: Uuid,
    name: String,
}

#[derive(Deserialize)]
pub(crate) struct NamedResource {
    name: String,
}

#[derive(Deserialize)]
pub(crate) struct NewExpense {
    name: String,
    date: NaiveDate,
    currency: String,
    paid_by: Uuid,
    store: Option<String>,
    items: Vec<NewItem>,
}

#[derive(Deserialize)]
struct NewItem {
    name: String,
    quantity: i32,
    price: String,
    tax_rate: Option<String>,
    participant_ids: Vec<Uuid>,
}

struct ExpenseItem {
    name: String,
    quantity: i32,
    price: BigDecimal,
    tax_rate: BigDecimal,
    participant_ids: Vec<Uuid>,
}

impl TryFrom<NewItem> for ExpenseItem {
    type Error = ApiError;

    fn try_from(item: NewItem) -> Result<Self, Self::Error> {
        let name = name(&item.name)?.to_owned();
        if item.quantity <= 0 {
            return Err(ApiError::Invalid("Quantity must be positive"));
        }
        let count = item.participant_ids.len();
        if count == 0
            || item.participant_ids.iter().collect::<HashSet<_>>().len() != count
            || i64::try_from(count).map_or(true, |count| count > SHARE_UNITS)
        {
            return Err(ApiError::Invalid(
                "Choose distinct participants for each line item",
            ));
        }
        let price = decimal(&item.price)?;
        let tax_rate = decimal(item.tax_rate.as_deref().unwrap_or("0"))?;
        if tax_rate > 100 {
            return Err(ApiError::Invalid(
                "Tax rate must be between 0 and 100 percent",
            ));
        }
        Ok(Self {
            name,
            quantity: item.quantity,
            price,
            tax_rate,
            participant_ids: item.participant_ids,
        })
    }
}

#[derive(Serialize)]
pub(crate) struct SavedExpense {
    id: Uuid,
    total_amount: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewTransfer {
    from_participant_id: Uuid,
    to_participant_id: Uuid,
    date: NaiveDate,
    currency: String,
    amount: String,
    notes: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct SavedTransfer {
    id: Uuid,
}

#[derive(FromRow, Serialize)]
struct Balance {
    participant_id: Uuid,
    currency: String,
    balance: String,
    #[serde(skip)]
    outstanding: bool,
}

#[derive(Serialize)]
pub(crate) struct GroupBalances {
    all_settled: bool,
    balances: Vec<Balance>,
}

pub(crate) async fn list_currencies(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<Json<Vec<String>>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    let currencies = sqlx::query_scalar("SELECT code FROM public.currency ORDER BY code")
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(currencies))
}

pub(crate) async fn list_groups(
    State(state): State<AppState>,
    identity: Identity,
) -> Result<Json<Vec<Group>>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    let groups = sqlx::query_as(
        "SELECT g.id, g.name, g.archived_at,
            NOT EXISTS (SELECT 1 FROM public.participant_balance b
                        WHERE b.group_id = g.id AND abs(b.balance) >= 0.01) AS all_settled
         FROM public.expense_group g ORDER BY g.archived_at NULLS FIRST, g.name, g.id",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(groups))
}

pub(crate) async fn create_group(
    State(state): State<AppState>,
    identity: Identity,
    Json(input): Json<NamedResource>,
) -> Result<(StatusCode, Json<Group>), ApiError> {
    identity.require(Permission::CreateGroup)?;
    let group = sqlx::query_as(
        "INSERT INTO public.expense_group (name) VALUES ($1)
         RETURNING id, name, archived_at, true AS all_settled",
    )
    .bind(name(&input.name)?)
    .fetch_one(&state.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(group)))
}

pub(crate) async fn list_participants(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
) -> Result<Json<Vec<Participant>>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    require_group(&state.pool, group_id).await?;
    let participants = sqlx::query_as(
        "SELECT id, name FROM public.participant WHERE group_id = $1 ORDER BY name, id",
    )
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(participants))
}

pub(crate) async fn add_participant(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
    Json(input): Json<NamedResource>,
) -> Result<(StatusCode, Json<Participant>), ApiError> {
    identity.require(Permission::ManageParticipants)?;
    let mut transaction = state.pool.begin().await?;
    require_active_group(&mut transaction, group_id).await?;
    let participant = sqlx::query_as(
        "INSERT INTO public.participant (group_id, name) VALUES ($1, $2) RETURNING id, name",
    )
    .bind(group_id)
    .bind(name(&input.name)?)
    .fetch_one(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(participant)))
}

pub(crate) async fn add_expense(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
    Json(input): Json<NewExpense>,
) -> Result<(StatusCode, Json<SavedExpense>), ApiError> {
    identity.require(Permission::WriteTransactions)?;
    let expense_name = name(&input.name)?;
    if input.items.is_empty() {
        return Err(ApiError::Invalid("Add at least one line item"));
    }
    let items = input
        .items
        .into_iter()
        .map(ExpenseItem::try_from)
        .collect::<Result<Vec<_>, _>>()?;

    let mut transaction = state.pool.begin().await?;
    require_active_group(&mut transaction, group_id).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO public.purchase (group_id, name, date, currency, paid_by, store)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(group_id)
    .bind(expense_name)
    .bind(input.date)
    .bind(input.currency)
    .bind(input.paid_by)
    .bind(input.store)
    .fetch_one(&mut *transaction)
    .await?;

    for item in items {
        let detail_id: Uuid = sqlx::query_scalar(
            "INSERT INTO public.purchase_detail (group_id, purchase_id, item_name, quantity, price, tax_rate)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        )
        .bind(group_id)
        .bind(id)
        .bind(item.name)
        .bind(item.quantity)
        .bind(item.price)
        .bind(item.tax_rate)
        .fetch_one(&mut *transaction)
        .await?;

        let rates = equal_rates(item.participant_ids.len())?;
        sqlx::query(
            "INSERT INTO public.purchase_detail_share (group_id, purchase_detail_id, participant_id, share_rate)
             SELECT $1, $2, split.participant_id, split.share_rate
             FROM unnest($3::uuid[], $4::numeric[]) AS split(participant_id, share_rate)",
        )
        .bind(group_id)
        .bind(detail_id)
        .bind(item.participant_ids)
        .bind(rates)
        .execute(&mut *transaction)
        .await?;
    }

    let total_amount = sqlx::query_scalar(
        "SELECT total_amount::text FROM public.purchase_total WHERE group_id = $1 AND purchase_id = $2",
    )
    .bind(group_id)
    .bind(id)
    .fetch_one(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(SavedExpense { id, total_amount })))
}

pub(crate) async fn add_transfer(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
    Json(input): Json<NewTransfer>,
) -> Result<(StatusCode, Json<SavedTransfer>), ApiError> {
    identity.require(Permission::WriteTransactions)?;
    let amount = decimal(&input.amount)?;
    if amount == 0 {
        return Err(ApiError::Invalid("Transfer amount must be positive"));
    }
    if input.from_participant_id == input.to_participant_id {
        return Err(ApiError::Invalid("Choose a different sender and recipient"));
    }
    let mut transaction = state.pool.begin().await?;
    require_active_group(&mut transaction, group_id).await?;
    let id = sqlx::query_scalar(
        "INSERT INTO public.payment (group_id, from_participant_id, to_participant_id, date, currency, amount, notes)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(group_id)
    .bind(input.from_participant_id)
    .bind(input.to_participant_id)
    .bind(input.date)
    .bind(input.currency)
    .bind(amount)
    .bind(input.notes)
    .fetch_one(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(SavedTransfer { id })))
}

pub(crate) async fn group_balances(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
) -> Result<Json<GroupBalances>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    require_group(&state.pool, group_id).await?;
    let balances: Vec<Balance> = sqlx::query_as(
        "SELECT participant_id, currency, balance::text, abs(balance) >= 0.01 AS outstanding
         FROM public.participant_balance WHERE group_id = $1 ORDER BY currency, participant_id",
    )
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?;
    let all_settled = balances.iter().all(|balance| !balance.outstanding);
    Ok(Json(GroupBalances {
        all_settled,
        balances,
    }))
}

async fn require_group(pool: &PgPool, group_id: Uuid) -> Result<(), ApiError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM public.expense_group WHERE id = $1)")
            .bind(group_id)
            .fetch_one(pool)
            .await?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

async fn require_active_group(
    transaction: &mut Transaction<'_, Postgres>,
    group_id: Uuid,
) -> Result<(), ApiError> {
    let archived = sqlx::query_scalar::<_, bool>(
        "SELECT archived_at IS NOT NULL FROM public.expense_group WHERE id = $1 FOR SHARE",
    )
    .bind(group_id)
    .fetch_optional(&mut **transaction)
    .await?
    .ok_or(ApiError::NotFound)?;
    if archived {
        Err(ApiError::Archived)
    } else {
        Ok(())
    }
}

fn name(value: &str) -> Result<&str, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 255 {
        return Err(ApiError::Invalid("Name must contain 1–255 characters"));
    }
    Ok(value)
}

fn decimal(value: &str) -> Result<BigDecimal, ApiError> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if !(1..=12).contains(&whole.len())
        || fraction.len() > 8
        || value.ends_with('.')
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return Err(ApiError::Invalid(
            "Use a nonnegative decimal with up to 12 whole and 8 fractional digits",
        ));
    }
    value
        .parse()
        .map_err(|_| ApiError::Invalid("Invalid amount"))
}

fn equal_rates(count: usize) -> Result<Vec<BigDecimal>, ApiError> {
    let count =
        i64::try_from(count).map_err(|_| ApiError::Invalid("Too many split participants"))?;
    if !(1..=SHARE_UNITS).contains(&count) {
        return Err(ApiError::Invalid("Choose participants for each line item"));
    }
    // Allocate any residual share units in the request order so the stored rates sum to one.
    let base = SHARE_UNITS / count;
    let remainder = SHARE_UNITS % count;
    Ok((0..count)
        .map(|index| {
            BigDecimal::new(
                (base + i64::from(index < remainder)).into(),
                i64::from(SHARE_SCALE),
            )
        })
        .collect())
}
