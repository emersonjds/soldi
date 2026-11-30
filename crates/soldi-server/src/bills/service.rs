use chrono::NaiveDate;
use soldi_types::bills::{Bill, CreateBill, PayBill, SetBillMonth, UpdateBill};
use soldi_types::categories::CategoryKind;
use soldi_types::transactions::{CreateTransaction, Transaction};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::domain::PlanPatch;
use super::{domain, repo};
use crate::error::AppError;
use crate::extract::CurrentUser;
use crate::months::domain::{first_of, month_end, parse_month};
use crate::{categories, cofrinhos, months, settings, transactions};

pub async fn list(
    pool: &PgPool,
    user: &CurrentUser,
    include_inactive: bool,
) -> Result<Vec<Bill>, AppError> {
    let mut conn = pool.acquire().await?;
    let this_month = first_of(crate::today_sao_paulo());
    Ok(repo::list(&mut conn, user.id, include_inactive, this_month).await?)
}

/// Rule 11: one of the caller's active `bill` categories.
async fn check_category(
    conn: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
    field: &str,
) -> Result<(), AppError> {
    if repo::bill_category_ids(conn, user.id, &[id])
        .await?
        .is_empty()
    {
        return Err(AppError::invalid(
            field,
            "must be one of your bill categories",
        ));
    }
    Ok(())
}

/// A bill pays and resumes only on a `bill` category; an archived one still counts.
async fn check_bill_kind(
    conn: &mut PgConnection,
    user: &CurrentUser,
    category_id: Uuid,
) -> Result<(), AppError> {
    if !repo::is_bill_category(conn, user.id, category_id).await? {
        return Err(AppError::invalid(
            "category_id",
            "must be one of your bill categories",
        ));
    }
    Ok(())
}

/// D28: a card never pays into `Economia` or a cofrinho.
async fn check_card_category(
    conn: &mut PgConnection,
    user: &CurrentUser,
    category_id: Uuid,
) -> Result<(), AppError> {
    if repo::is_savings_category(conn, user.id, category_id).await? {
        return Err(AppError::invalid(
            "category_id",
            "a card never pays into Economia or a cofrinho",
        ));
    }
    Ok(())
}

/// D30b: refuses when a spend on `card_id` dated one of `dates` would change a paid fatura.
pub async fn check_fatura_open(
    conn: &mut PgConnection,
    user: &CurrentUser,
    card_id: Option<Uuid>,
    dates: &[NaiveDate],
) -> Result<(), AppError> {
    let Some(id) = card_id else {
        return Ok(());
    };
    let Some(card) = repo::find_any_card(conn, user.id, id).await? else {
        return Ok(());
    };
    let closing_day = card.closing_day.unwrap_or_default();
    let months: Vec<NaiveDate> = dates
        .iter()
        .map(|date| first_of(domain::fatura_due(*date, closing_day, card.due_day)))
        .collect();
    if repo::paid_in(conn, user.id, card.id, &months).await? {
        return Err(domain::fatura_paid());
    }
    Ok(())
}

/// R8 (SOL-21), D44: with `transaction_id`, that entry becomes the new bill's payment; a monthly
/// series member brings its series. Same database transaction.
pub async fn create(
    pool: &PgPool,
    user: &CurrentUser,
    input: CreateBill,
    transaction_id: Option<Uuid>,
) -> Result<Bill, AppError> {
    let input = domain::check(input, "")?;
    if let (Some(n), Some(last)) = (input.installments, input.last_month) {
        domain::check_plan(n, last, first_of(crate::today_sao_paulo()))?;
    }
    if transaction_id.is_some() && input.closing_day.is_some() {
        return Err(AppError::invalid(
            "transaction_id",
            "an entry becomes a conta fixa, never a card",
        ));
    }
    let mut tx = pool.begin().await?;
    // D44: the series and the last day its members stay as payments.
    let mut series = None;
    if let Some(id) = transaction_id {
        let entry = transactions::repo::find(&mut tx, user.id, id)
            .await?
            .ok_or(AppError::NotFound)?;
        match &entry.series {
            None => transactions::domain::check_convertible(&entry)?,
            Some(member) => {
                transactions::domain::check_series_convertible(&entry)?;
                transactions::repo::lock_series(&mut tx, member.id).await?;
                // Re-read under the lock: a concurrent conversion may have taken the series.
                let still_member = transactions::repo::find(&mut tx, user.id, id)
                    .await?
                    .and_then(|entry| entry.series)
                    .is_some_and(|series| series.id == member.id);
                if !still_member {
                    return Err(transactions::domain::cannot_become_bill());
                }
                let through = month_end(first_of(crate::today_sao_paulo()));
                let blockers =
                    transactions::repo::series_blockers(&mut tx, user.id, member.id, through)
                        .await?;
                if blockers.mixed {
                    return Err(transactions::domain::cannot_become_bill());
                }
                if blockers.shared_month {
                    return Err(transactions::domain::series_shared_month());
                }
                series = Some((member.id, through));
            }
        }
    }
    let category_id = match input.category_id {
        Some(id) => {
            check_category(&mut tx, user, id, "category_id").await?;
            if input.closing_day.is_some() {
                check_card_category(&mut tx, user, id).await?;
            }
            id
        }
        None => {
            let id = categories::service::card_group(&mut tx, user).await?;
            check_card_category(&mut tx, user, id).await?;
            id
        }
    };
    let input = CreateBill {
        category_id: Some(category_id),
        ..input
    };
    let bill = repo::insert(&mut tx, user.id, &input).await?;
    match (transaction_id, series) {
        (Some(_), Some((series_id, through))) => {
            transactions::repo::link_series(&mut tx, user.id, series_id, bill.id, through).await?;
        }
        (Some(id), None) => {
            let today = crate::today_sao_paulo();
            let before = cofrinhos::service::lowest_days(&mut tx, user, today).await?;
            if !transactions::repo::link_bill(&mut tx, user.id, id, bill.id, bill.category_id)
                .await?
            {
                return Err(transactions::domain::cannot_become_bill());
            }
            cofrinhos::service::check_never_negative(&mut tx, user, today, &before).await?;
        }
        (None, _) => {}
    }
    tx.commit().await?;
    Ok(bill)
}

pub async fn update(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    patch: UpdateBill,
) -> Result<Bill, AppError> {
    let mut conn = pool.acquire().await?;
    let current = repo::find(&mut conn, user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    // D28: a conta fixa never turns into a card, so its past payments keep their meaning.
    if current.closing_day.is_none() && patch.closing_day.is_some() {
        return Err(AppError::invalid(
            "closing_day",
            "only a card has a closing day",
        ));
    }
    if current.closing_day.is_some() && patch.active == Some(false) {
        return Err(AppError::invalid(
            "active",
            "a card has no pause; delete it instead",
        ));
    }
    let plan = domain::plan_patch(patch.installments, patch.last_month)?;
    let (installments, set) = match plan {
        PlanPatch::Keep => (current.installments, None),
        PlanPatch::Drop if current.installments.is_none() => {
            return Err(AppError::invalid(
                "installments",
                "only a parcelado bill drops its parcelas",
            ));
        }
        PlanPatch::Drop => (None, None),
        PlanPatch::Set {
            installments,
            last_month,
        } => (Some(installments), Some(last_month)),
    };
    let category_id = patch.category_id.unwrap_or(current.category_id);
    let next = domain::check(
        CreateBill {
            name: patch.name.unwrap_or(current.name),
            amount: patch.amount.or(current.amount),
            due_day: patch.due_day.unwrap_or(current.due_day),
            category_id: Some(category_id),
            closing_day: patch.closing_day.or(current.closing_day),
            installments,
            last_month: set.or(installments.and(current.last_month)),
            variable: patch.variable.unwrap_or(current.variable),
        },
        "",
    )?;
    // A bill keeps an archived category until the user picks another one.
    if let Some(category_id) = patch.category_id.filter(|id| *id != current.category_id) {
        check_category(&mut conn, user, category_id, "category_id").await?;
        if next.closing_day.is_some() {
            check_card_category(&mut conn, user, category_id).await?;
        }
    }
    let this_month = first_of(crate::today_sao_paulo());
    if current.closing_day.is_some()
        && next.closing_day != current.closing_day
        && repo::paid_since(&mut conn, user.id, id, this_month).await?
    {
        return Err(domain::fatura_paid());
    }
    if let PlanPatch::Set {
        installments,
        last_month,
    } = plan
    {
        domain::check_plan(installments, last_month, this_month)?;
        if repo::last_paid(&mut conn, user.id, id)
            .await?
            .is_some_and(|paid| last_month < first_of(paid))
        {
            return Err(AppError::invalid("last_month", "must keep the paid months"));
        }
    }
    if (current.installments.is_some() || plan != PlanPatch::Keep) && patch.active.is_some() {
        return Err(AppError::invalid(
            "active",
            "a parcelado bill ends on its last parcela",
        ));
    }
    // D35: Parar keeps this month and any month paid ahead; Retomar after the end restarts D17,
    // and so does a plan on a stopped Fixo or a dropped plan (D46).
    let ended = current.last_month.is_some_and(|last| last < this_month);
    let (last_month, restart) = match patch.active {
        Some(false) if current.active => {
            let paid = repo::last_paid(&mut conn, user.id, id).await?;
            (
                Some(domain::stop_month(crate::today_sao_paulo(), paid)),
                false,
            )
        }
        Some(true) if !current.active => {
            check_bill_kind(&mut conn, user, category_id).await?;
            (None, ended)
        }
        None if set.is_some() && !current.active => {
            check_bill_kind(&mut conn, user, category_id).await?;
            (set, ended)
        }
        None if plan == PlanPatch::Drop => {
            if ended {
                check_bill_kind(&mut conn, user, category_id).await?;
            }
            (None, ended)
        }
        _ => (set.or(current.last_month), false),
    };
    repo::update(&mut conn, user.id, id, &next, last_month, restart)
        .await?
        .ok_or(AppError::NotFound)
}

pub async fn archive(pool: &PgPool, user: &CurrentUser, id: Uuid) -> Result<(), AppError> {
    let mut conn = pool.acquire().await?;
    match repo::archive(&mut conn, user.id, id).await? {
        true => Ok(()),
        false => Err(AppError::NotFound),
    }
}

/// Rules 2 to 4 and 12: one bill entry a month, inside `month` when given; D35: none after
/// `last_month`. D28: a card's
/// fatura needs its amount and stays payable once the card is archived.
pub async fn pay(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    month: Option<&str>,
    input: PayBill,
) -> Result<Transaction, AppError> {
    let month = month.map(parse_month).transpose()?;
    let mut conn = pool.begin().await?;
    let bill = repo::find_payable(&mut conn, user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    check_bill_kind(&mut conn, user, bill.category_id).await?;
    let paid_month = month.unwrap_or(first_of(input.date));
    // D58: settings before entries.
    settings::repo::find(&mut conn, user.id).await?;
    // D56: a PUT on this month commits before the amount is read, or waits for this payment.
    transactions::repo::lock_entries(&mut conn, user.id).await?;
    let amount = match input.amount {
        Some(amount) => Some(amount),
        None => repo::month_amount(&mut conn, user.id, bill.id, paid_month)
            .await?
            .or(bill.amount),
    }
    .ok_or_else(|| AppError::invalid("amount", "required for a card"))?;
    let entry = transactions::domain::check(CreateTransaction {
        date: input.date,
        amount,
        kind: CategoryKind::Bill,
        category_id: bill.category_id,
        note: None,
        repeat_months: None,
        repeat_every: None,
        installments: None,
        first_installment: None,
        open_ended: false,
        card_id: None,
    })?;
    if month.is_some_and(|first| !(first..=month_end(first)).contains(&entry.date)) {
        return Err(AppError::invalid("date", "must be in the month"));
    }
    if bill.last_month.is_some_and(|last| paid_month > last) {
        return Err(domain::bill_ended());
    }
    transactions::service::check_opening(&mut conn, user, entry.date).await?;
    transactions::service::check_room(&mut conn, user, 1).await?;
    let transaction_id =
        transactions::repo::insert(&mut conn, user.id, &entry, Some(bill.id), None, None, None)
            .await
            .map_err(transactions::service::paid_once)?;
    let paid = transactions::repo::find(&mut conn, user.id, transaction_id)
        .await?
        .ok_or(AppError::NotFound)?;
    conn.commit().await?;
    Ok(paid)
}

/// D55: pays each fixed-amount conta fixa due in `(auto_paid_through, today]` on its due date,
/// then moves every bill of the user to `today`. D42: stops silently at the ceiling, as D36.
pub async fn auto_pay(pool: &PgPool, user: &CurrentUser, today: NaiveDate) -> Result<(), AppError> {
    let mut conn = pool.acquire().await?;
    if !repo::any_behind(&mut conn, user.id, today).await? {
        return Ok(());
    }
    drop(conn);
    let mut tx = pool.begin().await?;
    // D58: settings before entries.
    let opening = settings::repo::find(&mut tx, user.id).await?.opening_date;
    transactions::repo::lock_entries(&mut tx, user.id).await?;
    // Re-read under the lock: a concurrent request may have caught up already.
    let read = repo::behind(&mut tx, user.id, today).await?;
    if read.is_empty() {
        tx.commit().await?;
        return Ok(());
    }
    let behind: std::collections::HashMap<Uuid, NaiveDate> = read.iter().copied().collect();
    let overrides = months::domain::bill_months(
        months::repo::bill_months(&mut tx, user.id, months::domain::first_of(opening), today)
            .await?,
    );
    let mut due: Vec<(NaiveDate, Uuid)> = months::repo::bills(&mut tx, user.id)
        .await?
        .iter()
        .filter_map(|bill| behind.get(&bill.id).map(|after| (bill, *after)))
        .flat_map(|(bill, after)| {
            months::domain::auto_paid(bill, &overrides, after, opening, today)
                .into_iter()
                .map(|date| (date, bill.id))
        })
        .collect();
    if !due.is_empty() {
        due.sort_unstable();
        let held = transactions::repo::count_period(&mut tx, user.id, None).await?;
        due.truncate(usize::try_from(transactions::domain::MAX_ENTRIES - held).unwrap_or(0));
        let (dates, ids): (Vec<NaiveDate>, Vec<Uuid>) = due.into_iter().unzip();
        transactions::repo::insert_auto_payments(&mut tx, user.id, &ids, &dates).await?;
    }
    repo::paid_through(&mut tx, user.id, &read, today).await?;
    tx.commit().await?;
    Ok(())
}

/// Rule 5: deletes the bill's entry of `month`.
pub async fn unpay(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    month: &str,
) -> Result<(), AppError> {
    let first = parse_month(month)?;
    let mut tx = pool.begin().await?;
    // D58: the payment may have been a deposit a later resgate spent.
    let today = crate::today_sao_paulo();
    let before = cofrinhos::service::lowest_days(&mut tx, user, today).await?;
    if !transactions::repo::delete_payment(&mut tx, user.id, id, first, month_end(first)).await? {
        return Err(AppError::NotFound);
    }
    cofrinhos::service::check_never_negative(&mut tx, user, today, &before).await?;
    tx.commit().await?;
    Ok(())
}

/// D56: `month`'s own amount or skip; never a card, outside the run or on a paid month.
pub async fn set_month(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    month: &str,
    input: SetBillMonth,
) -> Result<(), AppError> {
    let month = parse_month(month)?;
    let input = domain::check_month(input)?;
    let mut tx = pool.begin().await?;
    // D55's order is settings → entries → bill rows; a catch-up or a Pagar sees this month before or after.
    transactions::repo::lock_entries(&mut tx, user.id).await?;
    // `months::repo::bills` keeps archived cards; an archived bill is not found (R4).
    repo::find(&mut tx, user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let bills = months::repo::bills(&mut tx, user.id).await?;
    let bill = bills
        .iter()
        .find(|bill| bill.id == id)
        .ok_or(AppError::NotFound)?;
    domain::check_occurrence(bill, month)?;
    if repo::paid_in(&mut tx, user.id, id, &[month]).await? {
        return Err(AppError::conflict(
            "bill-already-paid",
            "This bill is already paid this month.",
        ));
    }
    repo::set_month(&mut tx, user.id, id, month, &input).await?;
    tx.commit().await?;
    Ok(())
}

/// D56: `month` follows the bill again; nothing to remove is fine.
pub async fn restore_month(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    month: &str,
) -> Result<(), AppError> {
    let month = parse_month(month)?;
    let mut tx = pool.begin().await?;
    transactions::repo::lock_entries(&mut tx, user.id).await?;
    repo::find(&mut tx, user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    repo::delete_month(&mut tx, user.id, id, month).await?;
    tx.commit().await?;
    Ok(())
}

/// Checks and inserts the onboarding bills; errors name `bills[i].<field>`.
pub async fn insert_all(
    conn: &mut PgConnection,
    user: &CurrentUser,
    bills: Vec<CreateBill>,
) -> Result<(), AppError> {
    let bills = bills
        .into_iter()
        .enumerate()
        .map(|(index, bill)| domain::check(bill, &format!("bills[{index}].")))
        .collect::<Result<Vec<_>, _>>()?;
    // D28: a card is created from Contas fixas only.
    if let Some(index) = bills.iter().position(|bill| bill.closing_day.is_some()) {
        return Err(AppError::invalid(
            &format!("bills[{index}].closing_day"),
            "a card is added from Contas fixas",
        ));
    }
    // D35: `check` already refuses `last_month` without `installments`.
    if let Some(index) = bills.iter().position(|bill| bill.installments.is_some()) {
        return Err(AppError::invalid(
            &format!("bills[{index}].installments"),
            "a parcelado conta fixa is added from Contas fixas",
        ));
    }
    // Cards are refused above and `check` requires a conta fixa's category.
    let ids: Vec<Uuid> = bills
        .iter()
        .map(|bill| {
            bill.category_id
                .expect("a conta fixa always has a category")
        })
        .collect();
    let allowed = repo::bill_category_ids(conn, user.id, &ids).await?;
    if let Some(index) = ids.iter().position(|id| !allowed.contains(id)) {
        return Err(AppError::invalid(
            &format!("bills[{index}].category_id"),
            "must be one of your bill categories",
        ));
    }
    Ok(repo::insert_all(conn, user.id, &bills).await?)
}
