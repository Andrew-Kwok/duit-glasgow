use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, Query, State},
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
        if item.participant_ids.is_empty()
            || item.participant_ids.iter().collect::<HashSet<_>>().len()
                != item.participant_ids.len()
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
    sent_amount: Option<String>,
    sent_currency: Option<String>,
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
    let split_scale: i32 =
        sqlx::query_scalar("SELECT minor_units FROM public.currency WHERE code = $1")
            .bind(&input.currency)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(ApiError::Invalid("Select a supported currency"))?;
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
        sqlx::query(
            "WITH detail AS (
                INSERT INTO public.purchase_detail
                    (group_id, purchase_id, item_name, quantity, price, tax_rate, split_scale)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                RETURNING id, round(total_price, split_scale) AS line_total,
                    power(10::numeric, -split_scale) AS minor_unit
             ), allocation AS (
                SELECT id, minor_unit, div(line_total, minor_unit) AS total_units,
                    cardinality($8::uuid[]) AS participant_count
                FROM detail
             )
             INSERT INTO public.purchase_detail_share (group_id, purchase_detail_id, participant_id, share_amount)
             SELECT $1, id, participant_id, minor_unit * (
                 div(total_units, participant_count) + (position <= mod(total_units, participant_count))::integer
             )
             FROM allocation CROSS JOIN unnest($8::uuid[]) WITH ORDINALITY AS split(participant_id, position)",
        )
        .bind(group_id)
        .bind(id)
        .bind(item.name)
        .bind(item.quantity)
        .bind(item.price)
        .bind(item.tax_rate)
        .bind(split_scale)
        .bind(item.participant_ids)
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
    let sent_amount = match (&input.sent_amount, &input.sent_currency) {
        (None, None) => None,
        (Some(sent), Some(currency)) if currency != &input.currency => {
            let sent = decimal(sent)?;
            if sent == 0 {
                return Err(ApiError::Invalid("Amount sent must be positive"));
            }
            Some(sent)
        }
        _ => {
            return Err(ApiError::Invalid(
                "Choose two different currencies for a converted transfer",
            ));
        }
    };
    let mut transaction = state.pool.begin().await?;
    require_active_group(&mut transaction, group_id).await?;
    let id = sqlx::query_scalar(
        "INSERT INTO public.payment (group_id, from_participant_id, to_participant_id, date, currency, amount, notes,
                                     sent_amount, sent_currency)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(group_id)
    .bind(input.from_participant_id)
    .bind(input.to_participant_id)
    .bind(input.date)
    .bind(input.currency)
    .bind(amount)
    .bind(input.notes)
    .bind(sent_amount)
    .bind(input.sent_currency)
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

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum TransactionKind {
    #[default]
    All,
    Expense,
    Transfer,
}

#[derive(Deserialize)]
pub(crate) struct TransactionQuery {
    #[serde(default)]
    kind: TransactionKind,
    page: Option<u32>,
    limit: Option<u32>,
}

#[derive(FromRow, Serialize)]
struct Activity {
    id: Uuid,
    kind: String,
    name: String,
    date: NaiveDate,
    currency: String,
    amount: String,
    sent_amount: Option<String>,
    sent_currency: Option<String>,
    sender: String,
    recipient: Option<String>,
    note: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct TransactionPage {
    transactions: Vec<Activity>,
    has_next: bool,
}

pub(crate) async fn group_transactions(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
    Query(query): Query<TransactionQuery>,
) -> Result<Json<TransactionPage>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    require_group(&state.pool, group_id).await?;
    let limit = query.limit.unwrap_or(20).clamp(1, 20);
    let offset = i64::from(query.page.unwrap_or(1).saturating_sub(1)) * i64::from(limit);
    let kind = match query.kind {
        TransactionKind::All => None,
        TransactionKind::Expense => Some("expense"),
        TransactionKind::Transfer => Some("transfer"),
    };
    let mut transactions = sqlx::query_as(
        "SELECT id, kind, name, date, currency, amount, sent_amount, sent_currency, sender, recipient, note
         FROM (
             SELECT p.id, 'expense' AS kind, p.name, p.date, p.currency, t.total_amount::text AS amount,
                    NULL::text AS sent_amount, NULL::text AS sent_currency, payer.name AS sender,
                    NULL::text AS recipient, p.store AS note, p.created_at
             FROM public.purchase p
             JOIN public.purchase_total t ON (t.group_id, t.purchase_id) = (p.group_id, p.id)
             JOIN public.participant payer ON (payer.group_id, payer.id) = (p.group_id, p.paid_by)
             WHERE p.group_id = $1 AND ($2::text IS NULL OR $2 = 'expense')
             UNION ALL
             SELECT p.id, 'transfer', 'Transfer', p.date, p.currency, p.amount::text,
                    p.sent_amount::text, p.sent_currency, sender.name, recipient.name, p.notes, p.created_at
             FROM public.payment p
             JOIN public.participant sender ON (sender.group_id, sender.id) = (p.group_id, p.from_participant_id)
             JOIN public.participant recipient ON (recipient.group_id, recipient.id) = (p.group_id, p.to_participant_id)
             WHERE p.group_id = $1 AND ($2::text IS NULL OR $2 = 'transfer')
         ) AS activity
         ORDER BY date DESC, created_at DESC, kind, id
         LIMIT $3 OFFSET $4",
    )
    .bind(group_id)
    .bind(kind)
    .bind(i64::from(limit + 1))
    .bind(offset)
    .fetch_all(&state.pool)
    .await?;
    let has_next = transactions.len() > limit as usize;
    transactions.truncate(limit as usize);
    Ok(Json(TransactionPage {
        transactions,
        has_next,
    }))
}

#[derive(FromRow, Serialize)]
pub(crate) struct ExpenseDetail {
    id: Uuid,
    item_name: String,
    quantity: i32,
    price: String,
    tax_rate: String,
    total: String,
    participants: Vec<String>,
}

pub(crate) async fn expense_details(
    State(state): State<AppState>,
    identity: Identity,
    Path((group_id, transaction_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<ExpenseDetail>>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    let details = sqlx::query_as(
        "SELECT d.id, d.item_name, d.quantity, d.price::text,
                d.tax_rate::text,
                round(coalesce(round(d.total_price, d.split_scale), d.total_price), 8)::text AS total,
                array(SELECT p.name FROM public.purchase_detail_share s
                      JOIN public.participant p ON (p.group_id, p.id) = (s.group_id, s.participant_id)
                      WHERE (s.group_id, s.purchase_detail_id) = (d.group_id, d.id)
                      ORDER BY p.name, p.id) AS participants
         FROM public.purchase_detail d
         WHERE d.group_id = $1 AND d.purchase_id = $2
         ORDER BY d.created_at, d.id",
    )
    .bind(group_id)
    .bind(transaction_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(details))
}

#[derive(FromRow, Serialize)]
pub(crate) struct Spending {
    participant_id: Uuid,
    currency: String,
    amount: String,
}

pub(crate) async fn group_spending(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
) -> Result<Json<Vec<Spending>>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    require_group(&state.pool, group_id).await?;
    let spending = sqlx::query_as(
        "SELECT s.participant_id, p.currency,
                round(sum(coalesce(s.share_amount, d.total_price * s.share_rate)), 8)::text AS amount
         FROM public.purchase_detail_share s
         JOIN public.purchase_detail d ON (d.group_id, d.id) = (s.group_id, s.purchase_detail_id)
         JOIN public.purchase p ON (p.group_id, p.id) = (d.group_id, d.purchase_id)
         WHERE s.group_id = $1 GROUP BY s.participant_id, p.currency ORDER BY p.currency",
    )
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(spending))
}

#[derive(FromRow, Serialize)]
pub(crate) struct CurrencyPreferences {
    expense: Vec<String>,
    transfer: Vec<String>,
}

pub(crate) async fn currency_preferences(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
) -> Result<Json<CurrencyPreferences>, ApiError> {
    identity.require(Permission::ReadLedger)?;
    require_group(&state.pool, group_id).await?;
    let preferences = sqlx::query_as(
        "WITH recent_expenses AS (
             SELECT currency, row_number() OVER (ORDER BY created_at DESC, id DESC) AS recency
             FROM public.purchase WHERE group_id = $1
             ORDER BY created_at DESC, id DESC LIMIT 5
         ), recent_transfers AS (
             SELECT coalesce(sent_currency, currency) AS currency,
                    row_number() OVER (ORDER BY created_at DESC, id DESC) AS recency
             FROM public.payment WHERE group_id = $1 ORDER BY created_at DESC, id DESC LIMIT 5
         )
         SELECT array(SELECT currency FROM recent_expenses GROUP BY currency
                      ORDER BY count(*) DESC, min(recency)) AS expense,
                array(SELECT currency FROM recent_transfers GROUP BY currency
                      ORDER BY count(*) DESC, min(recency)) AS transfer",
    )
    .bind(group_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(preferences))
}

pub(crate) async fn delete_expense(
    State(state): State<AppState>,
    identity: Identity,
    Path((group_id, transaction_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    delete_transaction(
        state,
        identity,
        group_id,
        transaction_id,
        "DELETE FROM public.purchase WHERE group_id = $1 AND id = $2",
    )
    .await
}

pub(crate) async fn delete_transfer(
    State(state): State<AppState>,
    identity: Identity,
    Path((group_id, transaction_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    delete_transaction(
        state,
        identity,
        group_id,
        transaction_id,
        "DELETE FROM public.payment WHERE group_id = $1 AND id = $2",
    )
    .await
}

async fn delete_transaction(
    state: AppState,
    identity: Identity,
    group_id: Uuid,
    transaction_id: Uuid,
    query: &str,
) -> Result<StatusCode, ApiError> {
    identity.require(Permission::WriteTransactions)?;
    let mut transaction = state.pool.begin().await?;
    require_active_group(&mut transaction, group_id).await?;
    let deleted = sqlx::query(query)
        .bind(group_id)
        .bind(transaction_id)
        .execute(&mut *transaction)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn archive_group(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    set_archive(state, identity, group_id, true).await
}

pub(crate) async fn unarchive_group(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    set_archive(state, identity, group_id, false).await
}

async fn set_archive(
    state: AppState,
    identity: Identity,
    group_id: Uuid,
    archived: bool,
) -> Result<StatusCode, ApiError> {
    identity.require(Permission::ManageGroups)?;
    let update = sqlx::query(
        "UPDATE public.expense_group
         SET archived_at = CASE WHEN $2 THEN coalesce(archived_at, now()) ELSE NULL END
         WHERE id = $1",
    )
    .bind(group_id)
    .bind(archived)
    .execute(&state.pool)
    .await?;
    if update.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn delete_group(
    State(state): State<AppState>,
    identity: Identity,
    Path(group_id): Path<Uuid>,
    Json(confirmation): Json<NamedResource>,
) -> Result<StatusCode, ApiError> {
    identity.require(Permission::ManageGroups)?;
    let mut transaction = state.pool.begin().await?;
    let (name, archived) = sqlx::query_as::<_, (String, bool)>(
        "SELECT name, archived_at IS NOT NULL FROM public.expense_group WHERE id = $1 FOR UPDATE",
    )
    .bind(group_id)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or(ApiError::NotFound)?;
    if !archived {
        return Err(ApiError::RequiresArchive);
    }
    if name != confirmation.name {
        return Err(ApiError::Invalid("Enter the exact group name"));
    }
    sqlx::query("UPDATE public.expense_group SET archived_at = NULL WHERE id = $1")
        .bind(group_id)
        .execute(&mut *transaction)
        .await?;
    for query in [
        "DELETE FROM public.payment WHERE group_id = $1",
        "DELETE FROM public.purchase WHERE group_id = $1",
        "DELETE FROM public.participant WHERE group_id = $1",
        "DELETE FROM public.expense_group WHERE id = $1",
    ] {
        sqlx::query(query)
            .bind(group_id)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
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
