use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use soldi_types::categories::{Category, CategoryKind};
use soldi_types::cofrinhos::{Cofrinhos, Withdraw};
use soldi_types::transactions::{CreateTransaction, Transaction};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::{domain, repo};
use crate::error::AppError;
use crate::extract::CurrentUser;
use crate::{categories, months, settings, transactions};

/// `month` (`YYYY-MM`) picks `saved_this_month`; today's São Paulo month when absent.
pub async fn list(
    pool: &PgPool,
    user: &CurrentUser,
    month: Option<&str>,
) -> Result<Cofrinhos, AppError> {
    let today = crate::today_sao_paulo();
    let first = match month {
        Some(month) => months::domain::parse_month(month)?,
        None => today.with_day(1).unwrap_or(today),
    };
    let mut conn = pool.acquire().await?;
    let opening = settings::repo::find(&mut conn, user.id).await?.opening_date;
    let rows = repo::balances(&mut conn, user.id, opening, today).await?;
    let end = months::domain::month_end(first);
    let saved = months::repo::saved(&mut conn, user.id, first, end).await?;
    let next = repo::next_contributions(&mut conn, user.id, today).await?;
    Ok(domain::cofrinhos(rows, saved, next, today))
}

/// `Economia` or one of its active subcategories; 404 when the user has no such active
/// category, 422 `not-a-cofrinho` for any other.
async fn find_cofrinho(
    conn: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
) -> Result<Category, AppError> {
    let category = categories::repo::find_active(conn, user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let parent = match category.parent_id {
        Some(parent_id) => categories::repo::find_active(conn, user.id, parent_id).await?,
        None => None,
    };
    let economia = category.is_savings && category.kind == CategoryKind::Bill;
    if !economia && !categories::domain::is_cofrinho_parent(parent.as_ref()) {
        return Err(domain::not_a_cofrinho());
    }
    Ok(category)
}

pub async fn withdraw(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    input: Withdraw,
) -> Result<Transaction, AppError> {
    let mut tx = pool.begin().await?;
    let today = crate::today_sao_paulo();
    let before = lowest_days(&mut tx, user, today).await?;
    let cofrinho = find_cofrinho(&mut tx, user, id).await?;
    let resgate = categories::repo::savings(&mut tx, user.id, CategoryKind::Income).await?;
    let entry = transactions::domain::check(CreateTransaction {
        date: input.date,
        amount: input.amount,
        kind: CategoryKind::Income,
        category_id: resgate.id,
        note: input.note,
        repeat_months: None,
        repeat_every: None,
        installments: None,
        first_installment: None,
        open_ended: false,
        card_id: None,
    })?;
    domain::check_resgate_date(entry.date, today)?;
    transactions::service::check_opening(&mut tx, user, entry.date).await?;
    transactions::service::check_room(&mut tx, user, 1).await?;
    let transaction_id = transactions::repo::insert(
        &mut tx,
        user.id,
        &entry,
        None,
        Some(cofrinho.id),
        None,
        None,
    )
    .await?;
    check_never_negative(&mut tx, user, today, &before).await?;
    tx.commit().await?;
    Ok(Transaction {
        cofrinho_id: Some(cofrinho.id),
        ..transactions::domain::transaction(transaction_id, entry, resgate, None)
    })
}

/// D58: each cofrinho's lowest day, under the user's settings lock (B6), so a write checked
/// against it runs alone. One lock order for every writer: series, category rows, settings,
/// entries.
/// ponytail: reads every cofrinho of the user, B5 leaves the untouched ones as they are; per-id
/// filter if one user's cofrinho days outgrow a query.
pub async fn lowest_days(
    conn: &mut PgConnection,
    user: &CurrentUser,
    today: NaiveDate,
) -> Result<HashMap<Uuid, Decimal>, AppError> {
    let opening = settings::repo::find(conn, user.id).await?.opening_date;
    let mut days: HashMap<Uuid, Vec<(NaiveDate, Decimal)>> = HashMap::new();
    for (id, date, amount) in repo::days(conn, user.id, opening, today).await? {
        days.entry(id).or_default().push((date, amount));
    }
    Ok(days
        .into_iter()
        .map(|(id, rows)| (id, domain::lowest(&rows, opening, today)))
        .collect())
}

/// D58 (B3, B5): after a write, against [`lowest_days`] taken before it in the same transaction.
pub async fn check_never_negative(
    conn: &mut PgConnection,
    user: &CurrentUser,
    today: NaiveDate,
    before: &HashMap<Uuid, Decimal>,
) -> Result<(), AppError> {
    let after = lowest_days(conn, user, today).await?;
    domain::check_never_negative(before, &after)
}

pub async fn movements(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    limit: i64,
) -> Result<Vec<Transaction>, AppError> {
    if !(1..=200).contains(&limit) {
        return Err(AppError::invalid("limit", "must be 1 to 200"));
    }
    let mut conn = pool.acquire().await?;
    find_cofrinho(&mut conn, user, id).await?;
    Ok(transactions::repo::movements(&mut conn, user.id, id, limit).await?)
}
