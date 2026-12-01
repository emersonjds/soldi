use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::categories::{Category, CategoryKind};

/// `category` is the entry's category as it is now, archived or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Transaction {
    pub id: Uuid,
    pub date: NaiveDate,
    #[serde(serialize_with = "crate::money")]
    pub amount: Decimal,
    pub kind: CategoryKind,
    pub category: Category,
    pub note: Option<String>,
    /// The recurring bill this entry pays, if any.
    pub recurring_bill_id: Option<Uuid>,
    /// The cofrinho a resgate took money from.
    pub cofrinho_id: Option<Uuid>,
    /// The repeated run this entry belongs to, if any.
    pub series: Option<TransactionSeries>,
    /// The card a Diário spend went on; it weighs on the balance with the card's fatura (D28).
    pub card_id: Option<Uuid>,
}

/// Entries sharing `id` were launched together by `repeat_months`; counted at read time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TransactionSeries {
    pub id: Uuid,
    /// 1-based, by date; counts the parcelas paid before the first written one.
    pub position: i64,
    /// The members, the parcelas paid before the first written one included; on an open series,
    /// the members written so far.
    pub total: i64,
    /// The date of the series' last member; growth continues after it, by `every`.
    pub last_date: NaiveDate,
    pub every: RepeatEvery,
    /// Grows with no end: members are written ahead as months are read (D36).
    pub open_ended: bool,
}

/// The step between a series' entries (D32); a running series never changes it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[cfg_attr(
    feature = "sqlx",
    derive(sqlx::Encode, sqlx::Decode),
    sqlx(rename_all = "lowercase")
)]
#[serde(rename_all = "lowercase")]
pub enum RepeatEvery {
    #[default]
    Month,
    Week,
    Year,
    Day,
}

impl RepeatEvery {
    pub fn as_str(self) -> &'static str {
        match self {
            RepeatEvery::Month => "month",
            RepeatEvery::Week => "week",
            RepeatEvery::Year => "year",
            RepeatEvery::Day => "day",
        }
    }
}

/// Which entries of a series a change or a deletion reaches; `this` when absent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Only this entry; it stays in its series.
    #[default]
    This,
    /// This entry and the series' entries dated on or after it; a new day of the month moves them all.
    Following,
    /// Every member of the series, earlier ones included (D33).
    All,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTransaction {
    pub date: NaiveDate,
    /// Greater than zero, up to two decimal places; never rounded.
    #[serde(with = "rust_decimal::serde::str")]
    #[schema(value_type = String)]
    pub amount: Decimal,
    /// Must equal the category's kind.
    pub kind: CategoryKind,
    /// One of the caller's active categories.
    pub category_id: Uuid,
    /// Up to 500 characters; blank means none.
    #[serde(default)]
    pub note: Option<String>,
    /// 2 to 60 entries, this one included, one `repeat_every` apart (a month: the same day, the
    /// month's last day when shorter); absent means just this one.
    #[serde(default)]
    #[schema(minimum = 2, maximum = 60)]
    pub repeat_months: Option<i16>,
    /// The step of `repeat_months`; absent means `month`. Only with `repeat_months`, or `month`
    /// with `installments`.
    #[serde(default)]
    pub repeat_every: Option<RepeatEvery>,
    /// 2 to 60 monthly parcelas splitting `amount`, the total: each `amount / n` truncated to
    /// cents, the last takes the remainder (D16); dated like `repeat_months`; not with it.
    #[serde(default)]
    #[schema(minimum = 2, maximum = 60)]
    pub installments: Option<i16>,
    /// The parcela this entry is, 1 to `installments`; earlier ones are not written. Absent: 1.
    #[serde(default)]
    #[schema(minimum = 1, maximum = 60)]
    pub first_installment: Option<i16>,
    /// Repeats every `repeat_every` with no end; members are written ahead as months are read
    /// (D36). `income` or `daily` (a card spend included), not with `repeat_months` or `installments`.
    #[serde(default)]
    pub open_ended: bool,
    /// One of the caller's unarchived cards; only on a `daily` entry.
    #[serde(default)]
    pub card_id: Option<Uuid>,
}

/// Absent fields stay as they are; `"note": null` clears the note, `"card_id": null` the card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTransaction {
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    #[schema(value_type = Option<String>)]
    pub amount: Option<Decimal>,
    #[serde(default)]
    pub kind: Option<CategoryKind>,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default, deserialize_with = "crate::nullable_field")]
    #[schema(value_type = Option<String>, nullable)]
    pub note: Option<Option<String>>,
    /// How many entries the series counts, 2 to 60: starts a series from an entry outside one,
    /// or adds or removes members at the end of this entry's series (never one dated before it).
    #[serde(default)]
    #[schema(minimum = 2, maximum = 60)]
    pub repeat_months: Option<i16>,
    /// The step of a series `repeat_months` starts from an entry outside one; on a member it must
    /// equal the series' step.
    #[serde(default)]
    pub repeat_every: Option<RepeatEvery>,
    /// D36: `true` makes the entry's series, or the entry itself, Fixo with no end (Tornar fixo);
    /// `false` on an open member deletes the later members and closes the series (Parar série).
    #[serde(default)]
    pub open_ended: Option<bool>,
    /// A new card must be one of the caller's unarchived cards; keeping an archived one is fine.
    #[serde(default, deserialize_with = "crate::nullable_field")]
    #[schema(value_type = Option<Uuid>, nullable)]
    pub card_id: Option<Option<Uuid>>,
}

/// How many of the caller's entries a period holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TransactionCount {
    pub count: i64,
}

/// How many of the caller's entries a period deletion removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DeletedTransactions {
    pub deleted: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn amounts_are_strings_and_a_null_note_clears_it() {
        let create: CreateTransaction = serde_json::from_value(json!({
            "date": "2026-11-05", "amount": "10.005", "kind": "daily", "category_id": uuid::Uuid::nil()
        }))
        .unwrap();
        assert_eq!(create.amount.to_string(), "10.005");
        assert_eq!(create.note, None);
        let split: CreateTransaction = serde_json::from_value(json!({
            "date": "2026-11-05", "amount": "1000.01", "kind": "bill", "category_id": uuid::Uuid::nil(), "installments": 10
        }))
        .unwrap();
        assert_eq!((split.installments, create.installments), (Some(10), None));

        let patch: UpdateTransaction = serde_json::from_value(json!({ "note": null })).unwrap();
        assert_eq!(patch.note, Some(None));
        assert_eq!(patch.amount, None);
        let untouched: UpdateTransaction = serde_json::from_value(json!({})).unwrap();
        assert_eq!(untouched.note, None);
    }
}
