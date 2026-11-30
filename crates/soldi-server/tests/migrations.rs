use sqlx::PgPool;
use uuid::Uuid;

/// Runs every migration before `version`, so a test can seed the old shape first.
async fn migrate_before(pool: &PgPool, version: i64) {
    for migration in sqlx::migrate!().iter().filter(|m| m.version < version) {
        sqlx::raw_sql(migration.sql.clone())
            .execute(pool)
            .await
            .unwrap();
    }
}

async fn migrate_from(pool: &PgPool, version: i64) {
    for migration in sqlx::migrate!().iter().filter(|m| m.version >= version) {
        sqlx::raw_sql(migration.sql.clone())
            .execute(pool)
            .await
            .unwrap();
    }
}

/// Runs the migrations from `from` up to, not including, `before`.
async fn migrate_between(pool: &PgPool, from: i64, before: i64) {
    for migration in sqlx::migrate!()
        .iter()
        .filter(|m| (from..before).contains(&m.version))
    {
        sqlx::raw_sql(migration.sql.clone())
            .execute(pool)
            .await
            .unwrap();
    }
}

async fn user(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (email, name) VALUES ($1, 'Ana') RETURNING id")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn cofrinhos_backfill_economia_and_resgate_once_per_user(pool: PgPool) {
    migrate_before(&pool, 13).await;
    let ana = user(&pool, "ana@example.com").await;
    let bia = user(&pool, "bia@example.com").await;
    sqlx::query(
        "INSERT INTO categories (user_id, name, kind, icon, color) VALUES ($1, 'economia', 'bill', 'coins', 'cat-3')",
    )
    .bind(bia)
    .execute(&pool)
    .await
    .unwrap();

    migrate_from(&pool, 13).await;

    let rows: Vec<(Uuid, String, String, String, String)> = sqlx::query_as(
        "SELECT user_id, name, kind, icon, color FROM categories WHERE is_savings ORDER BY user_id = $1 DESC, kind",
    )
    .bind(ana)
    .fetch_all(&pool)
    .await
    .unwrap();
    let ana_rows: Vec<_> = rows.iter().filter(|row| row.0 == ana).collect();
    assert_eq!(
        ana_rows
            .iter()
            .map(|row| (
                row.1.as_str(),
                row.2.as_str(),
                row.3.as_str(),
                row.4.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("Economia", "bill", "piggy-bank", "cat-11"),
            ("Resgate", "income", "piggy-bank", "cat-11")
        ]
    );
    let bia_rows: Vec<_> = rows.iter().filter(|row| row.0 == bia).collect();
    assert_eq!(bia_rows.len(), 2);
    assert_eq!(bia_rows[0].1, "economia");
    let leftovers: (Option<String>, i64) = sqlx::query_as(
        "SELECT to_regclass('savings')::text, (SELECT count(*) FROM information_schema.columns
         WHERE table_name = 'settings' AND column_name = 'savings_goal_pct')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(leftovers, (None, 0));
    let duplicate = sqlx::query(
        "INSERT INTO categories (user_id, name, kind, icon, color, is_savings) VALUES ($1, 'Outra', 'bill', 'x', 'cat-1', true)",
    )
    .bind(ana)
    .execute(&pool)
    .await;
    assert!(duplicate.is_err());
}

async fn category(
    pool: &PgPool,
    user_id: Uuid,
    name: &str,
    kind: &str,
    color: &str,
    parent: Option<Uuid>,
    archived: bool,
) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO categories (user_id, name, kind, icon, color, parent_id, archived_at)
         VALUES ($1, $2, $3, 'x', $4, $5, CASE WHEN $6 THEN now() END) RETURNING id",
    )
    .bind(user_id)
    .bind(name)
    .bind(kind)
    .bind(color)
    .bind(parent)
    .bind(archived)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn color_of(pool: &PgPool, id: Uuid) -> String {
    sqlx::query_scalar("SELECT color FROM categories WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn unique_colors_recolor_later_duplicates_and_children_wear_the_parents(pool: PgPool) {
    migrate_before(&pool, 16).await;
    let ana = user(&pool, "ana@example.com").await;
    let bia = user(&pool, "bia@example.com").await;
    let mercado = category(&pool, ana, "Mercado", "daily", "cat-1", None, false).await;
    let pets = category(&pool, ana, "Pets", "daily", "cat-1", None, false).await;
    category(&pool, ana, "Lazer", "daily", "cat-2", None, false).await;
    let casa = category(&pool, ana, "Casa", "daily", "cat-2", None, false).await;
    category(&pool, ana, "Velha", "daily", "cat-3", None, true).await;
    let moveis = category(&pool, ana, "Móveis", "daily", "cat-7", Some(casa), false).await;
    let sofa = category(&pool, ana, "Sofá", "daily", "cat-8", Some(casa), true).await;
    category(&pool, ana, "Salário", "income", "cat-1", None, false).await;
    let bia_pets = category(&pool, bia, "Pets", "daily", "cat-1", None, false).await;
    let bia_mercado = category(&pool, bia, "Mercado", "daily", "cat-1", None, false).await;
    sqlx::query("UPDATE categories SET created_at = '2026-01-01' WHERE user_id = $1")
        .bind(bia)
        .execute(&pool)
        .await
        .unwrap();

    migrate_from(&pool, 16).await;

    let colors: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT user_id, name, color FROM categories ORDER BY user_id = $1 DESC, created_at, id",
    )
    .bind(ana)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(color_of(&pool, mercado).await, "cat-1");
    assert_eq!(color_of(&pool, pets).await, "cat-3");
    assert_eq!(color_of(&pool, casa).await, "cat-4");
    assert_eq!(color_of(&pool, moveis).await, "cat-4");
    assert_eq!(color_of(&pool, sofa).await, "cat-4");
    assert_eq!(
        colors
            .iter()
            .map(|row| (row.1.as_str(), row.2.as_str()))
            .filter(|row| row.0 == "Salário" || row.0 == "Velha")
            .collect::<Vec<_>>(),
        [("Velha", "cat-3"), ("Salário", "cat-1")]
    );
    assert_eq!(color_of(&pool, bia_mercado).await, "cat-1");
    assert_eq!(color_of(&pool, bia_pets).await, "cat-2");
    let free = sqlx::query(
        "INSERT INTO categories (user_id, name, kind, icon, color) VALUES ($1, 'Nova', 'daily', 'x', 'cat-24')",
    )
    .bind(ana)
    .execute(&pool)
    .await;
    assert!(free.is_ok());
    let taken = sqlx::query(
        "INSERT INTO categories (user_id, name, kind, icon, color) VALUES ($1, 'Outra', 'daily', 'x', 'cat-24')",
    )
    .bind(ana)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        taken.as_database_error().unwrap().constraint(),
        Some("categories_top_color_idx")
    );
}

#[sqlx::test(migrations = false)]
async fn active_since_backfills_the_sao_paulo_day_each_bill_was_registered(pool: PgPool) {
    migrate_before(&pool, 18).await;
    let ana = user(&pool, "ana@example.com").await;
    let luz = category(&pool, ana, "Luz", "bill", "cat-1", None, false).await;
    sqlx::query(
        "INSERT INTO recurring_bills (user_id, name, amount, due_day, category_id, created_at)
         VALUES ($1, 'Luz', 100, 10, $2, '2026-03-01T01:00:00Z')",
    )
    .bind(ana)
    .bind(luz)
    .execute(&pool)
    .await
    .unwrap();

    migrate_from(&pool, 18).await;

    let since: chrono::NaiveDate = sqlx::query_scalar("SELECT active_since FROM recurring_bills")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(since, "2026-02-28".parse().unwrap());
}

#[sqlx::test(migrations = false)]
async fn dropping_the_importer_keeps_imported_entries(pool: PgPool) {
    migrate_before(&pool, 19).await;
    let ana = user(&pool, "ana@example.com").await;
    let mercado = category(&pool, ana, "Mercado", "daily", "cat-1", None, false).await;
    sqlx::query(
        "INSERT INTO transactions (user_id, date, amount, kind, category_id, import_batch_id, import_year)
         VALUES ($1, '2025-03-10', 42.50, 'daily', $2, gen_random_uuid(), 2025)",
    )
    .bind(ana)
    .bind(mercado)
    .execute(&pool)
    .await
    .unwrap();

    migrate_from(&pool, 19).await;

    let leftovers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
         WHERE table_name = 'transactions' AND column_name LIKE 'import_%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let previews: Option<String> =
        sqlx::query_scalar("SELECT to_regclass('import_previews')::text")
            .fetch_one(&pool)
            .await
            .unwrap();
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM transactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((leftovers, previews, kept), (0, None, 1));
}

#[sqlx::test(migrations = false)]
async fn credit_cards_keep_every_bill_and_entry(pool: PgPool) {
    migrate_before(&pool, 20).await;
    let ana = user(&pool, "ana@example.com").await;
    let luz = category(&pool, ana, "Luz", "bill", "cat-1", None, false).await;
    let mercado = category(&pool, ana, "Mercado", "daily", "cat-2", None, false).await;
    sqlx::query(
        "INSERT INTO recurring_bills (user_id, name, amount, due_day, category_id)
         VALUES ($1, 'Luz', 100, 10, $2)",
    )
    .bind(ana)
    .bind(luz)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO transactions (user_id, date, amount, kind, category_id)
         VALUES ($1, '2026-11-05', 42.50, 'daily', $2)",
    )
    .bind(ana)
    .bind(mercado)
    .execute(&pool)
    .await
    .unwrap();

    migrate_between(&pool, 20, 26).await;

    let (amount, closing): (Option<rust_decimal::Decimal>, Option<i16>) =
        sqlx::query_as("SELECT amount, closing_day FROM recurring_bills")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((amount, closing), (Some("100".parse().unwrap()), None));
    let card: Option<Uuid> = sqlx::query_scalar("SELECT card_id FROM transactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(card, None);

    let bia = user(&pool, "bia@example.com").await;
    let feira = category(&pool, bia, "Feira", "daily", "cat-3", None, false).await;
    let porto: Uuid = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "INSERT INTO recurring_bills (user_id, name, due_day, category_id, closing_day)
         VALUES ('{ana}', 'Porto', 10, '{luz}', 3) RETURNING id"
    )))
    .fetch_one(&pool)
    .await
    .unwrap();
    for (sql, constraint) in [
        (
            format!(
                "INSERT INTO recurring_bills (user_id, name, amount, due_day, category_id, closing_day)
                 VALUES ('{ana}', 'Porto', 10, 10, '{luz}', 3)"
            ),
            "recurring_bills_card_amount",
        ),
        (
            format!(
                "INSERT INTO recurring_bills (user_id, name, due_day, category_id)
                 VALUES ('{ana}', 'Porto', 10, '{luz}')"
            ),
            "recurring_bills_card_amount",
        ),
        (
            format!(
                "INSERT INTO transactions (user_id, date, amount, kind, category_id, card_id)
                 VALUES ('{ana}', '2026-11-05', 10, 'bill', '{luz}', '{porto}')"
            ),
            "transactions_card_daily",
        ),
        (
            format!(
                "INSERT INTO transactions (user_id, date, amount, kind, category_id, card_id)
                 VALUES ('{bia}', '2026-11-05', 10, 'daily', '{feira}', '{porto}')"
            ),
            "transactions_card_fk",
        ),
    ] {
        let refused = sqlx::query(sqlx::AssertSqlSafe(sql.clone())).execute(&pool).await.unwrap_err();
        assert_eq!(
            refused.as_database_error().unwrap().constraint(),
            Some(constraint),
            "{sql}"
        );
    }

    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO transactions (user_id, date, amount, kind, category_id, card_id)
         VALUES ('{ana}', '2026-11-06', 30, 'daily', '{mercado}', '{porto}')"
    )))
    .execute(&pool)
    .await
    .unwrap();
    let spec = include_str!("../../../docs/specs/2026-11-12-categories-and-cards.md");
    let revert = spec
        .split("the revert, if ever needed, is:")
        .nth(1)
        .and_then(|rest| rest.split("```").nth(1))
        .unwrap()
        .trim_start_matches("sql");
    sqlx::raw_sql(revert).execute(&pool).await.unwrap();
    let (amount, active): (rust_decimal::Decimal, bool) =
        sqlx::query_as("SELECT amount, active FROM recurring_bills WHERE id = $1")
            .bind(porto)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((amount, active), ("0.01".parse().unwrap(), false));
}

#[sqlx::test(migrations = false)]
async fn d32_existing_series_rows_repeat_monthly_and_the_step_needs_a_series(pool: PgPool) {
    migrate_before(&pool, 21).await;
    let ana = user(&pool, "ana@example.com").await;
    let market: Uuid = sqlx::query_scalar(
        "INSERT INTO categories (user_id, name, kind, icon, color)
         VALUES ($1, 'Mercado', 'daily', 'shopping-cart', 'cat-1') RETURNING id",
    )
    .bind(ana)
    .fetch_one(&pool)
    .await
    .unwrap();
    let insert = "INSERT INTO transactions (user_id, date, amount, kind, category_id, series_id)
                  VALUES ($1, '2026-11-05', 10, 'daily', $2, $3)";
    for series_id in [Some(Uuid::new_v4()), None] {
        sqlx::query(insert)
            .bind(ana)
            .bind(market)
            .bind(series_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    migrate_from(&pool, 21).await;

    let steps: Vec<(bool, Option<String>)> = sqlx::query_as(
        "SELECT series_id IS NOT NULL, series_every FROM transactions ORDER BY series_id NULLS LAST",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(steps, [(true, Some("month".into())), (false, None)]);
    for (series_id, every) in [(Some(Uuid::new_v4()), None), (None, Some("week"))] {
        let refused = sqlx::query(
            "INSERT INTO transactions (user_id, date, amount, kind, category_id, series_id, series_every)
             VALUES ($1, '2026-11-06', 10, 'daily', $2, $3, $4)",
        )
        .bind(ana)
        .bind(market)
        .bind(series_id)
        .bind(every)
        .execute(&pool)
        .await;
        assert!(refused.is_err(), "{every:?}");
    }
}

#[sqlx::test(migrations = false)]
async fn d35_a_paused_bill_ends_at_its_last_paid_month_or_before_it_started(pool: PgPool) {
    migrate_before(&pool, 26).await;
    let ana = user(&pool, "ana@example.com").await;
    let bia = user(&pool, "bia@example.com").await;
    let luz = category(&pool, ana, "Luz", "bill", "cat-1", None, false).await;
    let theirs = category(&pool, bia, "Luz", "bill", "cat-1", None, false).await;
    let bill = |user: Uuid,
                category: Uuid,
                name: &'static str,
                active: bool,
                since: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO recurring_bills (user_id, name, amount, due_day, category_id, active, active_since)
                 VALUES ($1, $2, 100, 5, $3, $4, $5::date) RETURNING id",
            )
            .bind(user)
            .bind(name)
            .bind(category)
            .bind(active)
            .bind(since)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let pay = |user: Uuid, category: Uuid, bill: Uuid, date: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT INTO transactions (user_id, date, amount, kind, category_id, recurring_bill_id)
                 VALUES ($1, $2::date, 100, 'bill', $3, $4)",
            )
            .bind(user)
            .bind(date)
            .bind(category)
            .bind(bill)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    let paga = bill(ana, luz, "Paga", false, "2026-08-01").await;
    pay(ana, luz, paga, "2026-09-05").await;
    pay(ana, luz, paga, "2026-10-05").await;
    let nunca = bill(ana, luz, "Nunca", false, "2026-11-05").await;
    let ativa = bill(ana, luz, "Ativa", true, "2026-01-01").await;
    let deles = bill(bia, theirs, "Paga", false, "2026-01-01").await;
    pay(bia, theirs, deles, "2026-07-05").await;

    migrate_from(&pool, 26).await;

    let last: Vec<(Uuid, Option<chrono::NaiveDate>)> =
        sqlx::query_as("SELECT id, last_month FROM recurring_bills")
            .fetch_all(&pool)
            .await
            .unwrap();
    let month = |id: Uuid| last.iter().find(|row| row.0 == id).unwrap().1;
    let first = |text: &str| Some(text.parse::<chrono::NaiveDate>().unwrap());
    assert_eq!(month(paga), first("2026-10-01"));
    assert_eq!(month(nunca), first("2026-10-01"));
    assert_eq!(month(ativa), None);
    assert_eq!(month(deles), first("2026-07-01"));
    let columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
         WHERE table_name = 'recurring_bills' AND column_name = 'active'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(columns, 0);
    for (set, constraint) in [
        (
            "last_month = '2026-10-05'",
            "recurring_bills_last_month_check",
        ),
        ("installments = 6", "recurring_bills_installments_end"),
    ] {
        let refused = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE recurring_bills SET {set} WHERE id = '{ativa}'"
        )))
        .execute(&pool)
        .await
        .unwrap_err();
        assert_eq!(
            refused.as_database_error().unwrap().constraint(),
            Some(constraint),
            "{set}"
        );
    }
}

#[sqlx::test(migrations = false)]
async fn d36_series_start_closed_and_their_flags_need_a_series(pool: PgPool) {
    migrate_before(&pool, 27).await;
    let ana = user(&pool, "ana@example.com").await;
    let market: Uuid = sqlx::query_scalar(
        "INSERT INTO categories (user_id, name, kind, icon, color)
         VALUES ($1, 'Mercado', 'daily', 'shopping-cart', 'cat-1') RETURNING id",
    )
    .bind(ana)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO transactions (user_id, date, amount, kind, category_id, series_id, series_every)
         VALUES ($1, '2026-11-05', 10, 'daily', $2, $3, 'month')",
    )
    .bind(ana)
    .bind(market)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    migrate_from(&pool, 27).await;

    let flags: (bool, i16) = sqlx::query_as("SELECT series_open, series_offset FROM transactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flags, (false, 0));
    for (open, offset) in [(true, 0), (false, 2)] {
        let refused = sqlx::query(
            "INSERT INTO transactions (user_id, date, amount, kind, category_id, series_open, series_offset)
             VALUES ($1, '2026-11-06', 10, 'daily', $2, $3, $4)",
        )
        .bind(ana)
        .bind(market)
        .bind(open)
        .bind(offset)
        .execute(&pool)
        .await;
        assert!(refused.is_err(), "{open} {offset}");
    }
}

#[sqlx::test(migrations = false)]
async fn sol140_card_group_flags_the_active_top_level_fixa_cartao_once_per_user(pool: PgPool) {
    migrate_before(&pool, 29).await;
    let ana = user(&pool, "ana@example.com").await;
    let bia = user(&pool, "bia@example.com").await;
    let cleo = user(&pool, "cleo@example.com").await;
    let flagged = category(&pool, ana, "cartão", "bill", "cat-9", None, false).await;
    category(&pool, ana, "Porto", "bill", "cat-9", Some(flagged), false).await;
    category(&pool, ana, "Cartão", "bill", "cat-1", None, true).await;
    category(&pool, ana, "Cartão", "daily", "cat-2", None, false).await;
    category(&pool, bia, "Cartões", "bill", "cat-9", None, false).await;
    let casa = category(&pool, cleo, "Casa", "bill", "cat-6", None, false).await;
    category(&pool, cleo, "Cartão", "bill", "cat-6", Some(casa), false).await;

    migrate_from(&pool, 29).await;

    let flags: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM categories WHERE is_card_group")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(flags, vec![flagged]);
    let second = sqlx::query(
        "INSERT INTO categories (user_id, name, kind, icon, color, is_card_group)
         VALUES ($1, 'Outro', 'bill', 'x', 'cat-3', true)",
    )
    .bind(ana)
    .execute(&pool)
    .await;
    assert!(second.is_err());
}

#[sqlx::test(migrations = false)]
async fn sol164_the_daily_estimate_starts_empty_and_off_and_on_needs_a_value(pool: PgPool) {
    migrate_before(&pool, 31).await;
    let ana = user(&pool, "ana@example.com").await;
    sqlx::query("INSERT INTO settings (user_id, opening_date) VALUES ($1, '2026-11-05')")
        .bind(ana)
        .execute(&pool)
        .await
        .unwrap();

    migrate_from(&pool, 31).await;

    let estimate: (Option<rust_decimal::Decimal>, bool) =
        sqlx::query_as("SELECT daily_estimate, daily_estimate_on FROM settings")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(estimate, (None, false));
    let refused = sqlx::query("UPDATE settings SET daily_estimate_on = true")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("settings_daily_estimate_on_has_value"),
        "{refused}"
    );
    let out_of_range = sqlx::query("UPDATE settings SET daily_estimate = 10000.01")
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        out_of_range.as_database_error().unwrap().constraint(),
        Some("settings_daily_estimate_check")
    );
}

#[sqlx::test(migrations = false)]
async fn auto_paid_through_starts_the_day_before_the_migration(pool: PgPool) {
    migrate_before(&pool, 32).await;
    let ana = user(&pool, "ana@example.com").await;
    let luz = category(&pool, ana, "Luz", "bill", "cat-1", None, false).await;
    sqlx::query(
        "INSERT INTO recurring_bills (user_id, name, amount, due_day, category_id, created_at)
         VALUES ($1, 'Luz', 100, 10, $2, '2026-03-01T01:00:00Z')",
    )
    .bind(ana)
    .bind(luz)
    .execute(&pool)
    .await
    .unwrap();

    let today = "SELECT (now() AT TIME ZONE 'America/Sao_Paulo')::date";
    let before: chrono::NaiveDate = sqlx::query_scalar(today).fetch_one(&pool).await.unwrap();

    migrate_from(&pool, 32).await;

    let after: chrono::NaiveDate = sqlx::query_scalar(today).fetch_one(&pool).await.unwrap();
    let through: chrono::NaiveDate =
        sqlx::query_scalar("SELECT auto_paid_through FROM recurring_bills")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        (before..=after).contains(&through.succ_opt().unwrap()),
        "{through}"
    );
}

#[sqlx::test]
async fn sol173_bill_months_hold_an_amount_or_a_skip_of_the_users_own_bill(pool: PgPool) {
    let ana = user(&pool, "ana@example.com").await;
    let bob = user(&pool, "bob@example.com").await;
    let bill: Uuid = sqlx::query_scalar(
        "WITH cat AS (
             INSERT INTO categories (user_id, name, kind, icon, color)
             VALUES ($1, 'Casa', 'bill', 'home', 'cat-6') RETURNING id
         )
         INSERT INTO recurring_bills (user_id, category_id, name, amount, due_day)
         SELECT $1, id, 'Aluguel', 1500, 5 FROM cat
         RETURNING id",
    )
    .bind(ana)
    .fetch_one(&pool)
    .await
    .unwrap();
    let insert = |user: Uuid, month: &str, amount: Option<&str>, skipped: bool| {
        sqlx::query(
            "INSERT INTO bill_months (user_id, bill_id, month, amount, skipped)
             VALUES ($1, $2, $3::date, $4::numeric, $5)",
        )
        .bind(user)
        .bind(bill)
        .bind(month.to_owned())
        .bind(amount.map(str::to_owned))
        .bind(skipped)
        .execute(&pool)
    };

    insert(ana, "2026-12-01", Some("1100.00"), false)
        .await
        .unwrap();
    insert(ana, "2027-01-01", None, true).await.unwrap();
    assert!(
        insert(ana, "2027-02-01", None, false).await.is_err(),
        "neither amount nor skip"
    );
    assert!(
        insert(ana, "2027-03-01", Some("0"), false).await.is_err(),
        "amount above zero"
    );
    assert!(
        insert(ana, "2027-04-15", Some("10"), false).await.is_err(),
        "first of month"
    );
    assert!(
        insert(bob, "2027-05-01", Some("10"), false).await.is_err(),
        "another user's bill"
    );
    assert!(
        insert(ana, "2026-12-01", Some("5"), false).await.is_err(),
        "one row a month"
    );

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(ana)
        .execute(&pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM bill_months")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

async fn savings(pool: &PgPool, user_id: Uuid, name: &str, kind: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO categories (user_id, name, kind, icon, color, is_savings)
         VALUES ($1, $2, $3, 'x', 'cat-11', true) RETURNING id",
    )
    .bind(user_id)
    .bind(name)
    .bind(kind)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn movement(
    pool: &PgPool,
    user_id: Uuid,
    category: Uuid,
    cofrinho: Option<Uuid>,
    amount: &str,
) {
    let kind = if cofrinho.is_some() { "income" } else { "bill" };
    sqlx::query(
        "INSERT INTO transactions (user_id, date, amount, kind, category_id, cofrinho_id)
         VALUES ($1, '2026-11-20', $2::numeric, $3, $4, $5)",
    )
    .bind(user_id)
    .bind(amount)
    .bind(kind)
    .bind(category)
    .bind(cofrinho)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = false)]
async fn archived_cofrinhos_that_net_zero_lose_their_movements(pool: PgPool) {
    migrate_before(&pool, 34).await;
    let ana = user(&pool, "ana@example.com").await;
    let economia = savings(&pool, ana, "Economia", "bill").await;
    let resgate = savings(&pool, ana, "Resgate", "income").await;
    let emptied = category(&pool, ana, "Carro", "bill", "cat-11", Some(economia), true).await;
    let holding = category(&pool, ana, "Moto", "bill", "cat-11", Some(economia), true).await;
    let active = category(&pool, ana, "Casa", "bill", "cat-11", Some(economia), false).await;
    let saved_by_bill = category(&pool, ana, "Bike", "bill", "cat-11", Some(economia), true).await;
    for (cofrinho, deposit, taken) in [
        (emptied, "200", "200"),
        (holding, "200", "50"),
        (active, "30", "30"),
        (saved_by_bill, "100", "100"),
    ] {
        movement(&pool, ana, cofrinho, None, deposit).await;
        movement(&pool, ana, resgate, Some(cofrinho), taken).await;
    }
    let luz = category(&pool, ana, "Luz", "bill", "cat-1", None, false).await;
    sqlx::query(
        "WITH bill AS (
             INSERT INTO recurring_bills (user_id, name, amount, due_day, category_id)
             VALUES ($1, 'Guardar', 100, 10, $2) RETURNING id
         )
         UPDATE transactions SET recurring_bill_id = (SELECT id FROM bill) WHERE category_id = $3",
    )
    .bind(ana)
    .bind(luz)
    .bind(saved_by_bill)
    .execute(&pool)
    .await
    .unwrap();
    let bia = user(&pool, "bia@example.com").await;
    let bia_economia = savings(&pool, bia, "Economia", "bill").await;
    let bia_carro = category(
        &pool,
        bia,
        "Carro",
        "bill",
        "cat-11",
        Some(bia_economia),
        true,
    )
    .await;
    movement(&pool, bia, bia_carro, None, "70").await;

    migrate_from(&pool, 34).await;

    let mut left: Vec<(Uuid, Uuid, i64)> = sqlx::query_as(
        "SELECT user_id, COALESCE(cofrinho_id, category_id), count(*) FROM transactions
         GROUP BY 1, 2",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected = vec![
        (bia, bia_carro, 1),
        (ana, holding, 2),
        (ana, active, 2),
        (ana, saved_by_bill, 2),
    ];
    left.sort();
    expected.sort();
    assert_eq!(left, expected);
}
