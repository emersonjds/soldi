use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use soldi_types::cofrinhos::NextContribution;
use soldi_types::transactions::RepeatEvery;
use sqlx::PgConnection;
use uuid::Uuid;

use super::domain::Balance;

/// `Economia` and its active subcategories with their balances from `opening` to `today` (D58).
/// The `!` overrides hold on a database full of rows, where the plan hides the columns' nullability.
pub async fn balances(
    conn: &mut PgConnection,
    user_id: Uuid,
    opening: NaiveDate,
    today: NaiveDate,
) -> Result<Vec<Balance>, sqlx::Error> {
    sqlx::query_as!(
        Balance,
        r#"SELECT c.id AS "category_id!", c.name AS "name!", c.icon AS "icon!",
                  c.color AS "color!", c.target, c.deadline, c.note, c.is_savings AS "parent!",
                  COALESCE((SELECT SUM(t.amount) FROM transactions t
                            WHERE t.user_id = $1 AND t.category_id = c.id
                              AND t.date BETWEEN $2 AND $3), 0)
                  - COALESCE((SELECT SUM(t.amount) FROM transactions t
                              WHERE t.user_id = $1 AND t.cofrinho_id = c.id
                                AND t.date BETWEEN $2 AND $3), 0)
                  AS "balance!"
           FROM categories c LEFT JOIN categories p ON p.user_id = c.user_id AND p.id = c.parent_id
           WHERE c.user_id = $1 AND c.kind = 'bill' AND c.archived_at IS NULL
             AND (c.is_savings OR COALESCE(p.is_savings, false))"#,
        user_id,
        opening,
        today
    )
    .fetch_all(&mut *conn)
    .await
}

/// One cofrinho's entries minus its resgates from `opening` to `today` (D58).
pub async fn balance(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
    opening: NaiveDate,
    today: NaiveDate,
) -> Result<Decimal, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(CASE WHEN category_id = $2 THEN amount ELSE -amount END), 0)
                  AS "balance!"
           FROM transactions
           WHERE user_id = $1 AND (category_id = $2 OR cofrinho_id = $2)
             AND date BETWEEN $3 AND $4"#,
        user_id,
        id,
        opening,
        today
    )
    .fetch_one(&mut *conn)
    .await
}

/// D58: per cofrinho of the user, archived ones included, the net of its deposits and resgates
/// on each day from `opening` to `today`.
pub async fn days(
    conn: &mut PgConnection,
    user_id: Uuid,
    opening: NaiveDate,
    today: NaiveDate,
) -> Result<Vec<(Uuid, NaiveDate, Decimal)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"WITH cofrinhos AS (
               SELECT c.id FROM categories c
               LEFT JOIN categories p ON p.user_id = c.user_id AND p.id = c.parent_id
               WHERE c.user_id = $1 AND c.kind = 'bill'
                 AND (c.is_savings OR COALESCE(p.is_savings, false)))
           SELECT m.cofrinho AS "cofrinho!", m.date AS "date!", SUM(m.amount) AS "amount!"
           FROM (SELECT category_id AS cofrinho, date, amount FROM transactions
                 WHERE user_id = $1 AND date BETWEEN $2 AND $3
                   AND category_id IN (SELECT id FROM cofrinhos)
                 UNION ALL
                 SELECT cofrinho_id, date, -amount FROM transactions
                 WHERE user_id = $1 AND date BETWEEN $2 AND $3
                   AND cofrinho_id IN (SELECT id FROM cofrinhos)) m
           GROUP BY 1, 2"#,
        user_id,
        opening,
        today
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.cofrinho, row.date, row.amount))
        .collect())
}

/// SOL-190: whether an unarchived conta fixa of the user points at `id` or paid into it.
pub async fn has_bill(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM recurring_bills b
           WHERE b.user_id = $1 AND b.archived_at IS NULL
             AND (b.category_id = $2
                  OR EXISTS (SELECT 1 FROM transactions t
                             WHERE t.user_id = $1 AND t.recurring_bill_id = b.id
                               AND t.category_id = $2))) AS "exists!""#,
        user_id,
        id
    )
    .fetch_one(&mut *conn)
    .await
}

/// D57: every deposit into and resgate from `id`, any date.
pub async fn delete_movements(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM transactions WHERE user_id = $1 AND (category_id = $2 OR cofrinho_id = $2)",
        user_id,
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Per cofrinho, the earliest repeated entry dated after `today`, with its series' step.
pub async fn next_contributions(
    conn: &mut PgConnection,
    user_id: Uuid,
    today: NaiveDate,
) -> Result<HashMap<Uuid, NextContribution>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT DISTINCT ON (t.category_id) t.category_id, t.amount, t.date,
                  EXTRACT(DAY FROM t.date)::int2 AS "day!",
                  t.series_every AS "every: RepeatEvery"
           FROM transactions t JOIN categories c ON c.user_id = t.user_id AND c.id = t.category_id
           LEFT JOIN categories p ON p.user_id = c.user_id AND p.id = c.parent_id
           WHERE t.user_id = $1 AND c.kind = 'bill' AND t.series_id IS NOT NULL AND t.date > $2
             AND (c.is_savings OR COALESCE(p.is_savings, false))
           ORDER BY t.category_id, t.date, t.created_at, t.id"#,
        user_id,
        today
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let next = NextContribution {
                amount: row.amount,
                day: row.day,
                every: row.every.unwrap_or_default(),
                date: row.date,
            };
            (row.category_id, next)
        })
        .collect())
}
