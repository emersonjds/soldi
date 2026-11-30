use chrono::{Datelike, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::{BTreeMap, HashMap};

use soldi_types::categories::{Category, CategoryKind};
use soldi_types::cofrinhos::{Cofrinho, Cofrinhos, NextContribution};
use uuid::Uuid;

use crate::error::AppError;
use crate::reports::domain::percent;

/// `Economia` itself (`parent`) or one of its active subcategories, with its balance.
pub struct Balance {
    pub category_id: Uuid,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub target: Option<Decimal>,
    pub deadline: Option<NaiveDate>,
    pub note: Option<String>,
    pub parent: bool,
    pub balance: Decimal,
}

/// The months from `today`'s to `deadline`'s, both included; at least one.
pub fn months_left(today: NaiveDate, deadline: NaiveDate) -> u32 {
    let months =
        (deadline.year() - today.year()) * 12 + deadline.month() as i32 - today.month() as i32 + 1;
    months.max(1) as u32
}

pub fn cofrinho(row: Balance, today: NaiveDate) -> Cofrinho {
    let done = row.target.is_some_and(|target| row.balance >= target);
    let progress_pct = row
        .target
        .and_then(|target| percent(row.balance, target))
        .map(|pct| pct.min(Decimal::new(1000, 1)));
    let monthly_suggestion =
        row.target
            .zip(row.deadline)
            .filter(|_| !done)
            .map(|(target, deadline)| {
                ((target - row.balance) / Decimal::from(months_left(today, deadline)))
                    .round_dp_with_strategy(2, RoundingStrategy::MidpointNearestEven)
            });
    Cofrinho {
        category_id: row.category_id,
        name: match row.parent {
            true => "Sem objetivo".into(),
            false => row.name,
        },
        icon: row.icon,
        color: row.color,
        target: row.target,
        deadline: row.deadline,
        note: row.note,
        balance: row.balance,
        progress_pct,
        done,
        monthly_suggestion,
        parent: row.parent,
        next_contribution: None,
    }
}

pub fn cofrinhos(
    rows: Vec<Balance>,
    saved_this_month: Decimal,
    mut next: HashMap<Uuid, NextContribution>,
    today: NaiveDate,
) -> Cofrinhos {
    let total_saved = rows.iter().map(|row| row.balance).sum();
    let mut items: Vec<Cofrinho> = rows
        .into_iter()
        .filter(|row| !row.parent || row.balance > Decimal::ZERO)
        .map(|row| Cofrinho {
            next_contribution: next.remove(&row.category_id),
            ..cofrinho(row, today)
        })
        .collect();
    items.sort_by_cached_key(|item| (item.done, item.name.to_lowercase()));
    Cofrinhos {
        total_saved,
        saved_this_month,
        items,
    }
}

/// D58 (B3): the lowest running balance over the days from `opening` to `today`, zero before any
/// movement; `days` are `(date, signed amount)` rows in any order.
pub fn lowest(days: &[(NaiveDate, Decimal)], opening: NaiveDate, today: NaiveDate) -> Decimal {
    let mut by_day: BTreeMap<NaiveDate, Decimal> = BTreeMap::new();
    for (date, amount) in days
        .iter()
        .filter(|(date, _)| (opening..=today).contains(date))
    {
        *by_day.entry(*date).or_default() += amount;
    }
    by_day
        .values()
        .scan(Decimal::ZERO, |running, amount| {
            *running += amount;
            Some(*running)
        })
        .fold(Decimal::ZERO, Decimal::min)
}

/// D58 (B5): refuses when a cofrinho's lowest day falls below zero and below its lowest before.
pub fn check_never_negative(
    before: &HashMap<Uuid, Decimal>,
    after: &HashMap<Uuid, Decimal>,
) -> Result<(), AppError> {
    let worse = after.iter().any(|(id, low)| {
        *low < Decimal::ZERO && *low < before.get(id).copied().unwrap_or(Decimal::ZERO)
    });
    if worse {
        return Err(AppError::rule(
            "insufficient-cofrinho",
            "The cofrinho would hold less than nothing on some day.",
        ));
    }
    Ok(())
}

/// D58 (B2).
pub fn check_resgate_date(date: NaiveDate, today: NaiveDate) -> Result<(), AppError> {
    if date > today {
        return Err(AppError::rule(
            "future-resgate",
            "A resgate is dated today or earlier.",
        ));
    }
    Ok(())
}

/// Without a query: `Economia`, or a `bill` subcategory, which a cofrinho always is.
pub fn may_be_cofrinho(category: &Category) -> bool {
    category.kind == CategoryKind::Bill && (category.is_savings || category.parent_id.is_some())
}

pub fn check_empty(balance: Decimal) -> Result<(), AppError> {
    if balance > Decimal::ZERO {
        return Err(AppError::rule(
            "cofrinho-not-empty",
            "Withdraw everything before archiving the cofrinho.",
        ));
    }
    Ok(())
}

pub fn check_no_bill(has_bill: bool) -> Result<(), AppError> {
    if has_bill {
        return Err(AppError::rule(
            "cofrinho-has-bill",
            "Delete the conta fixa that saves into this cofrinho first.",
        ));
    }
    Ok(())
}

pub fn not_a_cofrinho() -> AppError {
    AppError::rule(
        "not-a-cofrinho",
        "The category is neither Economia nor one of its subcategories.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn money(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn row(name: &str, target: Option<&str>, deadline: Option<&str>, balance: &str) -> Balance {
        Balance {
            category_id: Uuid::nil(),
            name: name.into(),
            icon: "plane".into(),
            color: "cat-3".into(),
            target: target.map(money),
            deadline: deadline.map(date),
            note: None,
            parent: false,
            balance: money(balance),
        }
    }

    fn slug(result: Result<(), AppError>) -> &'static str {
        match result {
            Err(AppError::Rule { slug, .. }) => slug,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn deposits_500_and_a_resgate_of_200_leave_300_at_three_percent() {
        let balance = money("500") - money("200");

        let reserva = cofrinho(
            row(
                "Reserva",
                Some("10000"),
                Some("2027-06-30"),
                &balance.to_string(),
            ),
            date("2026-11-05"),
        );

        assert_eq!(reserva.balance, money("300"));
        assert_eq!(reserva.progress_pct.unwrap().to_string(), "3.0");
        assert!(!reserva.done);
        assert_eq!(reserva.monthly_suggestion.unwrap().to_string(), "1212.50");
    }

    #[test]
    fn a_suggestion_counts_this_month_and_the_deadlines_and_rounds_half_even() {
        assert_eq!(months_left(date("2026-11-05"), date("2027-06-30")), 8);
        assert_eq!(months_left(date("2026-11-05"), date("2026-11-30")), 1);
        assert_eq!(months_left(date("2026-11-05"), date("2025-01-01")), 1);
        let suggestion = |balance: &str| {
            cofrinho(
                row("Carro", Some("100.05"), Some("2027-01-31"), balance),
                date("2026-11-05"),
            )
            .monthly_suggestion
            .unwrap()
            .to_string()
        };
        assert_eq!(suggestion("0"), "33.35");
        assert_eq!(suggestion("100.04"), "0.00");
        let half = cofrinho(
            row("Casa", Some("0.25"), Some("2026-12-31"), "0"),
            date("2026-11-05"),
        );
        assert_eq!(half.monthly_suggestion.unwrap().to_string(), "0.12");
        assert_eq!(
            cofrinho(row("Casa", Some("10"), None, "0"), date("2026-11-05")).monthly_suggestion,
            None
        );
    }

    #[test]
    fn done_is_a_balance_at_the_target_and_progress_stops_at_100() {
        let today = date("2026-11-05");
        let at = cofrinho(row("Viagem", Some("100"), Some("2027-01-31"), "100"), today);
        let over = cofrinho(row("Viagem", Some("100"), None, "250"), today);
        let none = cofrinho(row("Estudos", None, None, "250"), today);

        assert!(at.done && over.done && !none.done);
        assert_eq!(at.monthly_suggestion, None);
        assert_eq!(over.progress_pct.unwrap().to_string(), "100.0");
        assert_eq!(none.progress_pct, None);
    }

    #[test]
    fn the_list_puts_done_last_then_names_and_economia_only_with_money() {
        let economia = |balance: &str| Balance {
            parent: true,
            ..row("Economia", None, None, balance)
        };
        let rows = |parent: &str| {
            vec![
                row("viagem", Some("10"), None, "10"),
                row("Reserva", None, None, "5"),
                economia(parent),
                row("Carro", None, None, "-2"),
            ]
        };

        let list = cofrinhos(rows("0"), money("7"), HashMap::new(), date("2026-11-05"));
        let with_money = cofrinhos(rows("3"), money("7"), HashMap::new(), date("2026-11-05"));

        let names = |list: &Cofrinhos| -> Vec<String> {
            list.items.iter().map(|item| item.name.clone()).collect()
        };
        assert_eq!(names(&list), ["Carro", "Reserva", "viagem"]);
        assert_eq!(list.total_saved, money("13"));
        assert_eq!(list.saved_this_month, money("7"));
        assert_eq!(
            names(&with_money),
            ["Carro", "Reserva", "Sem objetivo", "viagem"]
        );
        assert!(with_money.items[2].parent);
        assert_eq!(with_money.total_saved, money("16"));
    }

    #[test]
    fn archiving_with_money_and_a_resgate_dated_after_today_are_refused() {
        assert_eq!(slug(check_empty(money("0.01"))), "cofrinho-not-empty");
        assert!(check_empty(money("0")).is_ok());
        let today = date("2026-11-30");
        assert_eq!(
            slug(check_resgate_date(date("2026-12-01"), today)),
            "future-resgate"
        );
        assert!(check_resgate_date(today, today).is_ok());
    }

    #[test]
    fn d58_the_lowest_day_nets_each_day_from_the_opening_to_today() {
        let opening = date("2026-11-01");
        let today = date("2026-11-30");
        let rows = [
            (date("2026-11-10"), money("500")),
            (date("2026-11-05"), money("-300")),
            (date("2026-11-10"), money("-100")),
            (date("2026-10-31"), money("-50")),
            (date("2026-12-01"), money("-900")),
        ];

        assert_eq!(lowest(&rows, opening, today), money("-300"));
        assert_eq!(lowest(&rows[..1], opening, today), money("0"));
        let same_day = [
            (date("2026-11-10"), money("-500")),
            (date("2026-11-10"), money("500")),
        ];
        assert_eq!(lowest(&same_day, opening, today), money("0"));
        let spent_later = [
            (date("2026-11-02"), money("500")),
            (date("2026-11-20"), money("-600")),
        ];
        assert_eq!(lowest(&spent_later, opening, today), money("-100"));
        assert_eq!(lowest(&[], opening, today), money("0"));
    }

    #[test]
    fn d58_a_write_is_refused_only_below_zero_and_below_the_lowest_day_before() {
        let (reserva, viagem) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let days = |rows: &[(Uuid, &str)]| -> HashMap<Uuid, Decimal> {
            rows.iter().map(|(id, low)| (*id, money(low))).collect()
        };
        let check = |before: &[(Uuid, &str)], after: &[(Uuid, &str)]| {
            check_never_negative(&days(before), &days(after))
        };

        assert!(check(&[(reserva, "0")], &[(reserva, "0")]).is_ok());
        assert!(check(&[(reserva, "0")], &[]).is_ok());
        assert_eq!(
            slug(check(&[(reserva, "0")], &[(reserva, "-0.01")])),
            "insufficient-cofrinho"
        );
        assert_eq!(slug(check(&[], &[(viagem, "-1")])), "insufficient-cofrinho");
        assert!(check(&[(reserva, "-400")], &[(reserva, "-300")]).is_ok());
        assert!(check(&[(reserva, "-400"), (viagem, "0")], &[(reserva, "-400")]).is_ok());
        assert_eq!(
            slug(check(&[(reserva, "-400")], &[(reserva, "-400.01")])),
            "insufficient-cofrinho"
        );
    }
}
