use soldi_types::bills::{Bill, CreateBill, SetBillMonth};
use sqlx::PgConnection;
use uuid::Uuid;

/// Unarchived bills by due day, then name; ones that ended before `this_month` only with
/// `include_inactive`.
pub async fn list(
    conn: &mut PgConnection,
    user_id: Uuid,
    include_inactive: bool,
    this_month: chrono::NaiveDate,
) -> Result<Vec<Bill>, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"SELECT id, category_id, name, amount, due_day,
                  (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                  last_month, installments, variable
         FROM recurring_bills
         WHERE user_id = $1 AND archived_at IS NULL
           AND ($2 OR last_month IS NULL OR last_month >= $3)
         ORDER BY due_day, lower(name), id"#,
        user_id,
        include_inactive,
        this_month
    )
    .fetch_all(&mut *conn)
    .await
}

/// An unarchived bill of the user.
pub async fn find(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<Option<Bill>, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"SELECT id, category_id, name, amount, due_day,
                  (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                  last_month, installments, variable
         FROM recurring_bills
         WHERE user_id = $1 AND id = $2 AND archived_at IS NULL"#,
        user_id,
        id
    )
    .fetch_optional(&mut *conn)
    .await
}

/// A bill the user can pay: unarchived, or an archived card whose faturas still owe (D28).
pub async fn find_payable(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<Option<Bill>, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"SELECT id, category_id, name, amount, due_day,
                  (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                  last_month, installments, variable
         FROM recurring_bills
         WHERE user_id = $1 AND id = $2 AND (archived_at IS NULL OR closing_day IS NOT NULL)"#,
        user_id,
        id
    )
    .fetch_optional(&mut *conn)
    .await
}

/// An unarchived card of the user (D28).
pub async fn find_card(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<Option<Bill>, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"SELECT id, category_id, name, amount, due_day,
                  (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                  last_month, installments, variable
         FROM recurring_bills
         WHERE user_id = $1 AND id = $2 AND archived_at IS NULL AND closing_day IS NOT NULL"#,
        user_id,
        id
    )
    .fetch_optional(&mut *conn)
    .await
}

pub async fn insert(
    conn: &mut PgConnection,
    user_id: Uuid,
    bill: &CreateBill,
) -> Result<Bill, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"INSERT INTO recurring_bills
             (user_id, name, amount, due_day, category_id, closing_day, installments, last_month,
              variable, active_since, auto_paid_through)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10::date - 1)
         RETURNING id, category_id, name, amount, due_day,
                   (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                   last_month, installments, variable"#,
        user_id,
        bill.name,
        bill.amount,
        bill.due_day,
        bill.category_id,
        bill.closing_day,
        bill.installments,
        bill.last_month,
        bill.variable,
        crate::today_sao_paulo()
    )
    .fetch_one(&mut *conn)
    .await
}

/// `Ok(None)` when the user has no unarchived bill with this id. D13: `restart` moves
/// `active_since` to the São Paulo today; D55: it and `variable` turning off auto-pay from today.
pub async fn update(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
    bill: &CreateBill,
    last_month: Option<chrono::NaiveDate>,
    restart: bool,
) -> Result<Option<Bill>, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"UPDATE recurring_bills
         SET name = $3, amount = $4, due_day = $5, category_id = $6, closing_day = $7,
             last_month = $8, installments = $10, variable = $11,
             active_since = CASE WHEN $9 THEN $12::date
                                 ELSE active_since END,
             auto_paid_through = CASE WHEN $9 OR (variable AND NOT $11)
                 THEN LEAST(auto_paid_through, $12::date - 1)
                 ELSE auto_paid_through END,
             updated_at = now()
         WHERE user_id = $1 AND id = $2 AND archived_at IS NULL
         RETURNING id, category_id, name, amount, due_day,
                   (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                   last_month, installments, variable"#,
        user_id,
        id,
        bill.name,
        bill.amount,
        bill.due_day,
        bill.category_id,
        bill.closing_day,
        last_month,
        restart,
        bill.installments,
        bill.variable,
        crate::today_sao_paulo()
    )
    .fetch_optional(&mut *conn)
    .await
}

/// The date of the bill's latest entry.
pub async fn last_paid(
    conn: &mut PgConnection,
    user_id: Uuid,
    bill_id: Uuid,
) -> Result<Option<chrono::NaiveDate>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT max(date) FROM transactions WHERE user_id = $1 AND recurring_bill_id = $2",
        user_id,
        bill_id
    )
    .fetch_one(&mut *conn)
    .await
}

/// Returns false when the user has no unarchived bill with this id.
pub async fn archive(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query!(
        "UPDATE recurring_bills SET archived_at = now(), updated_at = now()
         WHERE user_id = $1 AND id = $2 AND archived_at IS NULL",
        user_id,
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Which of `ids` are the user's active `bill` categories.
pub async fn bill_category_ids(
    conn: &mut PgConnection,
    user_id: Uuid,
    ids: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT id FROM categories
         WHERE user_id = $1 AND id = ANY($2) AND kind = 'bill' AND archived_at IS NULL",
        user_id,
        ids
    )
    .fetch_all(&mut *conn)
    .await
}

/// Whether the category is one of the user's `bill` categories, archived included.
pub async fn is_bill_category(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM categories
           WHERE user_id = $1 AND id = $2 AND kind = 'bill') AS "exists!""#,
        user_id,
        id
    )
    .fetch_one(&mut *conn)
    .await
}

pub async fn insert_all(
    conn: &mut PgConnection,
    user_id: Uuid,
    bills: &[CreateBill],
) -> Result<(), sqlx::Error> {
    let names: Vec<&str> = bills.iter().map(|bill| bill.name.as_str()).collect();
    let amounts: Vec<Option<rust_decimal::Decimal>> =
        bills.iter().map(|bill| bill.amount).collect();
    let due_days: Vec<i16> = bills.iter().map(|bill| bill.due_day).collect();
    let category_ids: Vec<Uuid> = bills
        .iter()
        .map(|bill| {
            bill.category_id
                .expect("a conta fixa always has a category")
        })
        .collect();
    let closing_days: Vec<Option<i16>> = bills.iter().map(|bill| bill.closing_day).collect();
    let variables: Vec<bool> = bills.iter().map(|bill| bill.variable).collect();
    sqlx::query!(
        "INSERT INTO recurring_bills
           (user_id, name, amount, due_day, category_id, closing_day, variable, active_since,
            auto_paid_through)
         SELECT $1, *, $8::date, $8::date - 1
         FROM UNNEST($2::text[], $3::numeric[], $4::smallint[], $5::uuid[], $6::smallint[],
                     $7::boolean[])",
        user_id,
        &names as &[&str],
        &amounts as &[Option<rust_decimal::Decimal>],
        &due_days,
        &category_ids,
        &closing_days as &[Option<i16>],
        &variables,
        crate::today_sao_paulo()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether the bill has an entry dated in one of `months` (each a first day).
pub async fn paid_in(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
    months: &[chrono::NaiveDate],
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM transactions
           WHERE user_id = $1 AND recurring_bill_id = $2
             AND date_trunc('month', date)::date = ANY($3)) AS "exists!""#,
        user_id,
        id,
        months
    )
    .fetch_one(&mut *conn)
    .await
}

/// D56: `month`'s own amount of the user's bill, when one is set.
pub async fn month_amount(
    conn: &mut PgConnection,
    user_id: Uuid,
    bill_id: Uuid,
    month: chrono::NaiveDate,
) -> Result<Option<rust_decimal::Decimal>, sqlx::Error> {
    Ok(sqlx::query_scalar!(
        "SELECT amount FROM bill_months WHERE user_id = $1 AND bill_id = $2 AND month = $3",
        user_id,
        bill_id,
        month
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// D56: stores `month`'s own amount or skip of the user's bill.
pub async fn set_month(
    conn: &mut PgConnection,
    user_id: Uuid,
    bill_id: Uuid,
    month: chrono::NaiveDate,
    input: &SetBillMonth,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO bill_months (user_id, bill_id, month, amount, skipped) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id, bill_id, month)
         DO UPDATE SET amount = EXCLUDED.amount, skipped = EXCLUDED.skipped, updated_at = now()",
        user_id,
        bill_id,
        month,
        input.amount,
        input.skipped
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// D56: `month` of the user's bill follows the bill again.
pub async fn delete_month(
    conn: &mut PgConnection,
    user_id: Uuid,
    bill_id: Uuid,
    month: chrono::NaiveDate,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM bill_months WHERE user_id = $1 AND bill_id = $2 AND month = $3",
        user_id,
        bill_id,
        month
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether the bill has an entry dated `from` or later.
pub async fn paid_since(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
    from: chrono::NaiveDate,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM transactions
           WHERE user_id = $1 AND recurring_bill_id = $2 AND date >= $3) AS "exists!""#,
        user_id,
        id,
        from
    )
    .fetch_one(&mut *conn)
    .await
}

/// `Economia` itself or one of its cofrinhos.
pub async fn is_savings_category(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM categories c
           LEFT JOIN categories p ON p.user_id = c.user_id AND p.id = c.parent_id
           WHERE c.user_id = $1 AND c.id = $2 AND (c.is_savings OR COALESCE(p.is_savings, false)))
           AS "exists!""#,
        user_id,
        id
    )
    .fetch_one(&mut *conn)
    .await
}

/// A card of the user, archived or not (D28).
pub async fn find_any_card(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<Option<Bill>, sqlx::Error> {
    sqlx::query_as!(
        Bill,
        r#"SELECT id, category_id, name, amount, due_day,
                  (last_month IS NULL OR installments IS NOT NULL) AS "active!", closing_day,
                  last_month, installments, variable
         FROM recurring_bills
         WHERE user_id = $1 AND id = $2 AND closing_day IS NOT NULL"#,
        user_id,
        id
    )
    .fetch_optional(&mut *conn)
    .await
}

/// D55: whether a bill of the user was last auto-paid before `today`.
pub async fn any_behind(
    conn: &mut PgConnection,
    user_id: Uuid,
    today: chrono::NaiveDate,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM recurring_bills
           WHERE user_id = $1 AND auto_paid_through < $2) AS "exists!""#,
        user_id,
        today
    )
    .fetch_one(&mut *conn)
    .await
}

/// D55: each bill of the user last auto-paid before `today`, with that day.
pub async fn behind(
    conn: &mut PgConnection,
    user_id: Uuid,
    today: chrono::NaiveDate,
) -> Result<Vec<(Uuid, chrono::NaiveDate)>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT id, auto_paid_through FROM recurring_bills
         WHERE user_id = $1 AND auto_paid_through < $2 ORDER BY id",
        user_id,
        today
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.id, row.auto_paid_through))
        .collect())
}

/// D55: the bills `read` behind under the lock count as auto-paid through `today`, each only if
/// its watermark did not move since; one created or resumed meanwhile pays on the next request.
pub async fn paid_through(
    conn: &mut PgConnection,
    user_id: Uuid,
    read: &[(Uuid, chrono::NaiveDate)],
    today: chrono::NaiveDate,
) -> Result<(), sqlx::Error> {
    let (ids, olds): (Vec<Uuid>, Vec<chrono::NaiveDate>) = read.iter().copied().unzip();
    sqlx::query!(
        "UPDATE recurring_bills b SET auto_paid_through = $2
         FROM UNNEST($3::uuid[], $4::date[]) AS r(id, old)
         WHERE b.user_id = $1 AND b.id = r.id AND b.auto_paid_through = r.old",
        user_id,
        today,
        &ids,
        &olds
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

    async fn user_with_categories(conn: &mut PgConnection, email: &str) -> Uuid {
        let user = crate::auth::repo::insert_user(conn, email, "Ana", "hash")
            .await
            .unwrap();
        crate::categories::repo::seed(conn, user.id, &crate::categories::domain::defaults())
            .await
            .unwrap();
        user.id
    }

    async fn category(conn: &mut PgConnection, user_id: Uuid, name: &str) -> Uuid {
        sqlx::query_scalar!(
            "SELECT id FROM categories WHERE user_id = $1 AND name = $2",
            user_id,
            name
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap()
    }

    fn this_month() -> chrono::NaiveDate {
        crate::months::domain::first_of(crate::today_sao_paulo())
    }

    fn bill(name: &str, amount: &str, due_day: i16, category_id: Uuid) -> CreateBill {
        CreateBill {
            name: name.into(),
            amount: Some(amount.parse().unwrap()),
            due_day,
            category_id: Some(category_id),
            closing_day: None,
            installments: None,
            last_month: None,
            variable: false,
        }
    }

    #[sqlx::test]
    async fn bills_are_listed_by_due_day_then_name_and_only_the_owners(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let ana = user_with_categories(&mut conn, "ana@example.com").await;
        let bia = user_with_categories(&mut conn, "bia@example.com").await;
        let rent = category(&mut conn, ana, "Aluguel").await;
        let light = category(&mut conn, ana, "Luz").await;
        insert_all(
            &mut conn,
            ana,
            &[
                bill("Luz", "120.5", 10, light),
                bill("Aluguel", "1500", 5, rent),
                bill("Água", "80", 10, light),
            ],
        )
        .await
        .unwrap();
        let theirs = category(&mut conn, bia, "Luz").await;
        insert_all(&mut conn, bia, &[bill("Luz", "99", 1, theirs)])
            .await
            .unwrap();

        let listed = list(&mut conn, ana, false, this_month()).await.unwrap();

        let names: Vec<&str> = listed.iter().map(|bill| bill.name.as_str()).collect();
        assert_eq!(names, ["Aluguel", "Água", "Luz"]);
        assert_eq!(listed[2].amount, Some("120.50".parse().unwrap()));
        assert_eq!((listed[2].due_day, listed[2].category_id), (10, light));
        assert!(listed[2].active);
        assert_eq!(
            list(&mut conn, bia, false, this_month())
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[sqlx::test]
    async fn archived_and_inactive_bills_leave_the_list(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let ana = user_with_categories(&mut conn, "ana@example.com").await;
        let light = category(&mut conn, ana, "Luz").await;
        insert_all(
            &mut conn,
            ana,
            &[
                bill("Luz", "1", 1, light),
                bill("Velha", "1", 1, light),
                bill("Pausada", "1", 1, light),
            ],
        )
        .await
        .unwrap();
        sqlx::query!("UPDATE recurring_bills SET archived_at = now() WHERE name = 'Velha'")
            .execute(&mut *conn)
            .await
            .unwrap();
        sqlx::query!("UPDATE recurring_bills SET last_month = '2026-01-01' WHERE name = 'Pausada'")
            .execute(&mut *conn)
            .await
            .unwrap();

        let listed = list(&mut conn, ana, false, this_month()).await.unwrap();

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Luz");
    }

    #[sqlx::test]
    async fn only_own_active_bill_categories_qualify(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let ana = user_with_categories(&mut conn, "ana@example.com").await;
        let bia = user_with_categories(&mut conn, "bia@example.com").await;
        let light = category(&mut conn, ana, "Luz").await;
        let rent = category(&mut conn, ana, "Aluguel").await;
        let market = category(&mut conn, ana, "Mercado").await;
        let theirs = category(&mut conn, bia, "Luz").await;
        crate::categories::repo::archive(&mut conn, ana, rent)
            .await
            .unwrap();

        let found = bill_category_ids(&mut conn, ana, &[light, rent, market, theirs])
            .await
            .unwrap();

        assert_eq!(found, [light]);
    }

    fn day(text: &str) -> chrono::NaiveDate {
        text.parse().unwrap()
    }

    async fn rent_of(conn: &mut PgConnection, email: &str) -> (Uuid, Uuid) {
        let user = user_with_categories(conn, email).await;
        let rent = category(conn, user, "Aluguel").await;
        insert_all(conn, user, &[bill("Aluguel", "1500", 10, rent)])
            .await
            .unwrap();
        let id = sqlx::query_scalar!("SELECT id FROM recurring_bills WHERE user_id = $1", user)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        sqlx::query!(
            "UPDATE recurring_bills SET auto_paid_through = '2026-09-20' WHERE id = $1",
            id
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        (user, id)
    }

    async fn payments(conn: &mut PgConnection, bill_id: Uuid) -> Vec<(chrono::NaiveDate, String)> {
        sqlx::query!(
            "SELECT date, amount::text AS \"amount!\" FROM transactions
             WHERE recurring_bill_id = $1 ORDER BY date",
            bill_id
        )
        .fetch_all(&mut *conn)
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.date, row.amount))
        .collect()
    }

    #[sqlx::test]
    async fn d55_only_the_users_bills_behind_today_are_found_and_moved(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let (ana, rent) = rent_of(&mut conn, "ana@example.com").await;
        let (bia, theirs) = rent_of(&mut conn, "bia@example.com").await;

        assert!(any_behind(&mut conn, ana, day("2026-11-25")).await.unwrap());
        assert!(!any_behind(&mut conn, ana, day("2026-09-20")).await.unwrap());
        assert_eq!(
            behind(&mut conn, ana, day("2026-11-25")).await.unwrap(),
            [(rent, day("2026-09-20"))]
        );

        let read = behind(&mut conn, ana, day("2026-11-25")).await.unwrap();
        paid_through(&mut conn, ana, &read, day("2026-11-25"))
            .await
            .unwrap();

        assert!(!any_behind(&mut conn, ana, day("2026-11-25")).await.unwrap());
        assert!(
            behind(&mut conn, ana, day("2026-11-25"))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            behind(&mut conn, bia, day("2026-11-25")).await.unwrap(),
            [(theirs, day("2026-09-20"))]
        );
    }

    #[sqlx::test]
    async fn d55_a_bill_created_or_resumed_after_the_read_keeps_its_watermark(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let (ana, rent) = rent_of(&mut conn, "ana@example.com").await;
        let light = category(&mut conn, ana, "Luz").await;
        insert_all(&mut conn, ana, &[bill("Luz", "200", 24, light)])
            .await
            .unwrap();
        sqlx::query!(
            "UPDATE recurring_bills SET auto_paid_through = '2026-11-25' WHERE id <> $1",
            rent
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        let read = behind(&mut conn, ana, day("2026-11-25")).await.unwrap();
        insert_all(&mut conn, ana, &[bill("Água", "90", 24, light)])
            .await
            .unwrap();
        sqlx::query!(
            "UPDATE recurring_bills SET auto_paid_through = '2026-11-24' WHERE id <> $1",
            rent
        )
        .execute(&mut *conn)
        .await
        .unwrap();

        paid_through(&mut conn, ana, &read, day("2026-11-25"))
            .await
            .unwrap();

        let left = behind(&mut conn, ana, day("2026-11-25")).await.unwrap();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(
            left.iter()
                .all(|(id, through)| *id != rent && *through == day("2026-11-24"))
        );
    }

    #[sqlx::test]
    async fn d55_auto_payments_insert_only_own_open_bill_months(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let (ana, rent) = rent_of(&mut conn, "ana@example.com").await;
        let (_, theirs) = rent_of(&mut conn, "bia@example.com").await;
        let rent_category = category(&mut conn, ana, "Aluguel").await;
        sqlx::query!(
            "INSERT INTO transactions (user_id, date, amount, kind, category_id, recurring_bill_id)
             VALUES ($1, '2026-10-05', 1400, 'bill', $2, $3)",
            ana,
            rent_category,
            rent
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        let dates = [day("2026-10-10"), day("2026-11-10")];

        let written = crate::transactions::repo::insert_auto_payments(
            &mut conn,
            ana,
            &[rent, rent, theirs],
            &[dates[0], dates[1], dates[1]],
        )
        .await
        .unwrap();

        assert_eq!(written, 1);
        assert_eq!(
            payments(&mut conn, rent).await,
            [
                (day("2026-10-05"), "1400.00".to_owned()),
                (dates[1], "1500.00".to_owned())
            ]
        );
        assert!(payments(&mut conn, theirs).await.is_empty());
    }

    #[sqlx::test]
    async fn d55_a_bill_on_a_category_no_longer_bill_is_not_auto_paid(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let (ana, rent) = rent_of(&mut conn, "ana@example.com").await;
        sqlx::query!(
            "UPDATE categories SET kind = 'daily' WHERE user_id = $1 AND name = 'Aluguel'",
            ana
        )
        .execute(&mut *conn)
        .await
        .unwrap();

        let written = crate::transactions::repo::insert_auto_payments(
            &mut conn,
            ana,
            &[rent],
            &[day("2026-11-10")],
        )
        .await
        .unwrap();

        assert_eq!(written, 0);
        assert!(payments(&mut conn, rent).await.is_empty());
    }
}
