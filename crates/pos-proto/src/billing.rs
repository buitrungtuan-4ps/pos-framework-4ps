// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The published `billing` config node: how long after it was paid a bill may still be voided at
//! the till ([ADR-0184](../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md)
//! decision 7, [ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)).
//!
//! A void after payment stays on the sale's own business date, so no rollup has to restate a
//! closed day. The default, [`SettledVoidWindow::BusinessDate`], is that and nothing narrower; a
//! store may narrow it to the shift that took the money. A document with no `billing` node, or a
//! node without the field, runs the default.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::money::Rounding;
use crate::wire_enum;
use crate::wire_enum::{Open, WireEnum, is_absent};

wire_enum! {
    /// How long after it was paid a bill may still be voided at the till.
    SettledVoidWindow, prefix = "SETTLED_VOID_WINDOW";
    /// While the store is still trading on the bill's own business date.
    BusinessDate = "BUSINESS_DATE",
    /// Only while the shift that took the money is open.
    Shift = "SHIFT",
}

wire_enum! {
    /// Who must agree before a parked card is confirmed as paid by hand
    /// ([ADR-0243](../../../docs/adr/0243-a-hand-confirmed-card-needs-a-manager.md)).
    CardConfirmApproval, prefix = "CARD_CONFIRM_APPROVAL";
    /// A manager, as a void needs. The default.
    Manager = "MANAGER",
    /// Nobody but the person confirming.
    None = "NONE",
}

wire_enum! {
    /// Whether a card may be recorded by hand at a store that has a card terminal
    /// ([ADR-0353](../../../docs/adr/0353-a-card-attempt-is-recorded-before-the-terminal-is-asked-and-holds-its-bill.md)
    /// decision 10). A store with no terminal always records it by hand.
    CardByHand, prefix = "CARD_BY_HAND";
    /// With a manager, as a card confirmed by hand needs. The default.
    Manager = "MANAGER",
    /// By the person taking the payment alone.
    Allowed = "ALLOWED",
    /// Never: every card goes through the terminal.
    Refused = "REFUSED",
}

wire_enum! {
    /// How a discount entered as a rate rounds to the currency's minor unit
    /// ([ADR-0314](../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)
    /// decision 4).
    DiscountRounding, prefix = "DISCOUNT_ROUNDING";
    /// Half a minor unit or more rounds up, less rounds down. The default.
    HalfUp = "HALF_UP",
    /// The fraction is dropped: the store never gives more than the exact figure.
    Down = "DOWN",
    /// Any fraction rounds up: the guest never gets less than the exact figure.
    Up = "UP",
    /// Half a minor unit rounds to the even figure; otherwise to the nearest.
    HalfEven = "HALF_EVEN",
}

impl DiscountRounding {
    /// The rounding the conversion takes. The amount a rate is taken of is never negative, so
    /// [`Rounding::Ceil`] is "up" and [`Rounding::TowardZero`] is "down".
    /// `DISCOUNT_ROUNDING_UNSPECIFIED` is half-up, the default.
    #[must_use]
    pub const fn rounding(self) -> Rounding {
        match self {
            Self::Unspecified | Self::HalfUp => Rounding::HalfUp,
            Self::Down => Rounding::TowardZero,
            Self::Up => Rounding::Ceil,
            Self::HalfEven => Rounding::HalfEven,
        }
    }
}

wire_enum! {
    /// Which ways the till offers to enter a discount (ADR-0314 decision 5).
    DiscountEntry, prefix = "DISCOUNT_ENTRY";
    /// An amount or a rate, as the person chooses. The default.
    AmountAndRate = "AMOUNT_AND_RATE",
    /// An amount only.
    Amount = "AMOUNT",
    /// A rate only.
    Rate = "RATE",
}

impl DiscountEntry {
    /// Whether a discount entered as an amount is taken.
    #[must_use]
    pub const fn takes_amount(self) -> bool {
        !matches!(self, Self::Rate)
    }

    /// Whether a discount entered as a rate is taken.
    #[must_use]
    pub const fn takes_rate(self) -> bool {
        !matches!(self, Self::Amount)
    }
}

/// The `billing` node.
///
/// No `deny_unknown_fields`, as for every published node: an edge on an older release applies a
/// node that carries a field it does not know, rather than refusing the whole document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedBilling {
    /// How long after it was paid a bill may still be voided. Read it through
    /// [`PublishedBilling::settled_void_window`], which gives an absent or unknown value its
    /// default. A token this release does not know is kept and written back as it came; a value
    /// that is not a token at all reads as absent. Left off the wire while absent.
    #[serde(default, deserialize_with = "token", skip_serializing_if = "is_absent")]
    pub settled_void_window: Open<SettledVoidWindow>,
    /// Whether a bill is paid only once a check showing what it now comes to has been printed
    /// ([ADR-0218](../../../docs/adr/0218-a-printed-check-is-an-event-every-till-sees.md)). Read it
    /// through [`PublishedBilling::check_before_payment`]: absent, or not `true` or `false`, is off.
    #[serde(
        default,
        deserialize_with = "flag",
        skip_serializing_if = "Option::is_none"
    )]
    pub check_before_payment: Option<bool>,
    /// Whether the till offers taking a bill in parts, one payment at a time
    /// ([ADR-0220](../../../docs/adr/0220-a-bill-takes-its-payments-one-at-a-time.md)). Read it
    /// through [`PublishedBilling::part_payments`]: absent, or not `true` or `false`, is on.
    #[serde(
        default,
        deserialize_with = "flag",
        skip_serializing_if = "Option::is_none"
    )]
    pub part_payments: Option<bool>,
    /// The most a line's new unit price may be on a price override, as a multiple of the price it
    /// was added at
    /// ([ADR-0219](../../../docs/adr/0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md)).
    /// Read it through [`PublishedBilling::price_override_max_multiple`]: absent, or not a whole
    /// number within [`PRICE_OVERRIDE_MAX_MULTIPLE`], is [`DEFAULT_PRICE_OVERRIDE_MAX_MULTIPLE`].
    #[serde(
        default,
        deserialize_with = "whole",
        skip_serializing_if = "Option::is_none"
    )]
    pub price_override_max_multiple: Option<i64>,
    /// Who must agree before a parked card is confirmed as paid by hand (ADR-0243). Read it
    /// through [`PublishedBilling::card_confirm_approval`]: anything but `NONE` is a manager.
    #[serde(default, deserialize_with = "token", skip_serializing_if = "is_absent")]
    pub card_confirm_approval: Open<CardConfirmApproval>,
    /// Whether a card may be recorded by hand beside a terminal (ADR-0353 decision 10). Read it through
    /// [`PublishedBilling::card_by_hand`]: absent or unknown is with a manager.
    #[serde(default, deserialize_with = "token", skip_serializing_if = "is_absent")]
    pub card_by_hand: Open<CardByHand>,
    /// How long the card terminal has to answer, in seconds, before the store records that it does not
    /// know the result ([ADR-0353](../../../docs/adr/0353-a-card-attempt-is-recorded-before-the-terminal-is-asked-and-holds-its-bill.md)).
    /// Read it through [`PublishedBilling::card_answer_wait_seconds`]: absent, or not a whole number
    /// within [`CARD_ANSWER_WAIT_SECONDS`], is [`DEFAULT_CARD_ANSWER_WAIT_SECONDS`].
    #[serde(
        default,
        deserialize_with = "whole",
        skip_serializing_if = "Option::is_none"
    )]
    pub card_answer_wait_seconds: Option<i64>,
    /// How a discount entered as a rate rounds (ADR-0314 decision 4). Read it through
    /// [`PublishedBilling::discount_rate_rounding`]: absent or unknown is half-up.
    #[serde(default, deserialize_with = "token", skip_serializing_if = "is_absent")]
    pub discount_rate_rounding: Open<DiscountRounding>,
    /// Which ways the till offers to enter a discount (ADR-0314 decision 5). Read it through
    /// [`PublishedBilling::discount_entry`]: absent or unknown is both.
    #[serde(default, deserialize_with = "token", skip_serializing_if = "is_absent")]
    pub discount_entry: Open<DiscountEntry>,
}

/// The multiples a store may publish as its price override's ceiling (ADR-0219).
pub const PRICE_OVERRIDE_MAX_MULTIPLE: RangeInclusive<i64> = 1..=100;

/// The ceiling until a store publishes its own: a new unit price at most a hundred times the price
/// the line was added at (ADR-0219, accepted by the owner on 2026-11-18).
pub const DEFAULT_PRICE_OVERRIDE_MAX_MULTIPLE: i64 = 100;

/// How long a store may let its card terminal take to answer, in seconds (ADR-0353).
pub const CARD_ANSWER_WAIT_SECONDS: RangeInclusive<i64> = 30..=300;

/// The wait until a store publishes its own. To be confirmed with the terminal's vendor (ADR-0353).
pub const DEFAULT_CARD_ANSWER_WAIT_SECONDS: i64 = 120;

impl PublishedBilling {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "billing";

    /// How long after it was paid a bill may still be voided.
    ///
    /// An absent value, `SETTLED_VOID_WINDOW_UNSPECIFIED`, and a value this release does not know
    /// all read as [`SettledVoidWindow::BusinessDate`], the default.
    #[must_use]
    pub fn settled_void_window(&self) -> SettledVoidWindow {
        match self.settled_void_window.known() {
            SettledVoidWindow::Unspecified | SettledVoidWindow::BusinessDate => {
                SettledVoidWindow::BusinessDate
            }
            SettledVoidWindow::Shift => SettledVoidWindow::Shift,
        }
    }

    /// Whether a bill is paid only once a fresh check has been printed for it (ADR-0218): off
    /// unless the store turns it on, which is what every store did before the setting existed.
    #[must_use]
    pub fn check_before_payment(&self) -> bool {
        self.check_before_payment.unwrap_or(false)
    }

    /// Who must agree before a parked card is confirmed by hand: a manager unless the store says
    /// [`CardConfirmApproval::None`] (ADR-0243), the safe default for money.
    #[must_use]
    pub fn card_confirm_approval(&self) -> CardConfirmApproval {
        match self.card_confirm_approval.known() {
            CardConfirmApproval::None => CardConfirmApproval::None,
            CardConfirmApproval::Unspecified | CardConfirmApproval::Manager => {
                CardConfirmApproval::Manager
            }
        }
    }

    /// Whether a card may be recorded by hand beside a terminal: with a manager unless the store says
    /// otherwise, the safe default for money.
    #[must_use]
    pub fn card_by_hand(&self) -> CardByHand {
        match self.card_by_hand.known() {
            CardByHand::Unspecified | CardByHand::Manager => CardByHand::Manager,
            CardByHand::Allowed => CardByHand::Allowed,
            CardByHand::Refused => CardByHand::Refused,
        }
    }

    /// How long the card terminal has to answer, in seconds: the node's number within
    /// [`CARD_ANSWER_WAIT_SECONDS`], and [`DEFAULT_CARD_ANSWER_WAIT_SECONDS`] otherwise.
    #[must_use]
    pub fn card_answer_wait_seconds(&self) -> i64 {
        self.card_answer_wait_seconds
            .filter(|seconds| CARD_ANSWER_WAIT_SECONDS.contains(seconds))
            .unwrap_or(DEFAULT_CARD_ANSWER_WAIT_SECONDS)
    }

    /// How a discount entered as a rate rounds to the minor unit (ADR-0314): the node's mode, and
    /// [`DiscountRounding::HalfUp`] for an absent, unspecified or unknown one.
    #[must_use]
    pub fn discount_rate_rounding(&self) -> DiscountRounding {
        match self.discount_rate_rounding.known() {
            DiscountRounding::Unspecified | DiscountRounding::HalfUp => DiscountRounding::HalfUp,
            DiscountRounding::Down => DiscountRounding::Down,
            DiscountRounding::Up => DiscountRounding::Up,
            DiscountRounding::HalfEven => DiscountRounding::HalfEven,
        }
    }

    /// Which ways the till offers to enter a discount (ADR-0314): the node's choice, and
    /// [`DiscountEntry::AmountAndRate`] for an absent, unspecified or unknown one.
    #[must_use]
    pub fn discount_entry(&self) -> DiscountEntry {
        match self.discount_entry.known() {
            DiscountEntry::Unspecified | DiscountEntry::AmountAndRate => {
                DiscountEntry::AmountAndRate
            }
            DiscountEntry::Amount => DiscountEntry::Amount,
            DiscountEntry::Rate => DiscountEntry::Rate,
        }
    }

    /// Whether a bill may be paid in parts, one payment at a time (ADR-0220): on unless the store
    /// turns it off, as a counter that is paid at once may.
    #[must_use]
    pub fn part_payments(&self) -> bool {
        self.part_payments.unwrap_or(true)
    }

    /// The most a line's new unit price may be, as a multiple of the price it was added at
    /// (ADR-0219): the node's number within [`PRICE_OVERRIDE_MAX_MULTIPLE`], and
    /// [`DEFAULT_PRICE_OVERRIDE_MAX_MULTIPLE`] otherwise.
    #[must_use]
    pub fn price_override_max_multiple(&self) -> i64 {
        self.price_override_max_multiple
            .filter(|multiple| PRICE_OVERRIDE_MAX_MULTIPLE.contains(multiple))
            .unwrap_or(DEFAULT_PRICE_OVERRIDE_MAX_MULTIPLE)
    }
}

/// A whole number as the node carries it, or nothing for a value that is not one, so the field
/// reads as its default rather than refusing the node.
fn whole<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(serde_json::Value::deserialize(deserializer)?.as_i64())
}

/// An on-or-off value as the node carries it, or nothing for a value that is not one, so the field
/// reads as its default rather than refusing the node.
fn flag<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(serde_json::Value::deserialize(deserializer)?.as_bool())
}

/// A window as the node carries it: a token, kept as it came where this release does not know it,
/// and nothing for a value that is not a token, so the field reads as its default.
fn token<'de, D, T>(deserializer: D) -> Result<Open<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: WireEnum,
{
    Ok(serde_json::Value::deserialize(deserializer)?
        .as_str()
        .map_or_else(Open::default, Open::parse))
}

#[cfg(test)]
mod tests {
    use super::{DiscountEntry, DiscountRounding, PublishedBilling, SettledVoidWindow};
    use crate::money::Rounding;

    /// ADR-0314: a rate rounds half-up and both entries are offered until a store says otherwise,
    /// and a value this release cannot read reads as the default rather than refusing the node.
    #[test]
    fn a_rate_rounds_half_up_and_both_entries_are_offered_until_a_store_says_otherwise() {
        for unset in [
            "{}",
            r#"{ "discount_rate_rounding": "DISCOUNT_ROUNDING_SIDEWAYS", "discount_entry": 3 }"#,
            r#"{ "discount_rate_rounding": null, "discount_entry": "DISCOUNT_ENTRY_UNSPECIFIED" }"#,
        ] {
            let billing = node(unset);
            assert_eq!(
                billing.discount_rate_rounding(),
                DiscountRounding::HalfUp,
                "{unset}"
            );
            assert_eq!(
                billing.discount_entry(),
                DiscountEntry::AmountAndRate,
                "{unset}"
            );
        }
        let set = node(
            r#"{ "discount_rate_rounding": "DISCOUNT_ROUNDING_DOWN", "discount_entry": "DISCOUNT_ENTRY_RATE" }"#,
        );
        assert_eq!(
            set.discount_rate_rounding().rounding(),
            Rounding::TowardZero
        );
        assert!(set.discount_entry().takes_rate() && !set.discount_entry().takes_amount());
        assert_eq!(DiscountRounding::Up.rounding(), Rounding::Ceil);
        assert_eq!(DiscountRounding::HalfEven.rounding(), Rounding::HalfEven);
        assert!(DiscountEntry::Amount.takes_amount() && !DiscountEntry::Amount.takes_rate());
    }

    fn node(text: &str) -> PublishedBilling {
        serde_json::from_str(text).expect("the node parses")
    }

    /// A node that sets nothing, or sets something this release cannot read, keeps a paid bill
    /// voidable for the rest of its business date.
    #[test]
    fn a_paid_bill_is_voidable_on_its_business_date_until_the_store_sets_otherwise() {
        for unset in [
            "{}",
            r#"{ "settled_void_window": "SETTLED_VOID_WINDOW_UNSPECIFIED" }"#,
            r#"{ "settled_void_window": "SETTLED_VOID_WINDOW_BUSINESS_DATE" }"#,
            r#"{ "settled_void_window": "SETTLED_VOID_WINDOW_WEEK" }"#,
            r#"{ "settled_void_window": 2 }"#,
            r#"{ "settled_void_window": null }"#,
        ] {
            assert_eq!(
                node(unset).settled_void_window(),
                SettledVoidWindow::BusinessDate,
                "{unset}"
            );
        }
        assert_eq!(
            serde_json::to_string(&PublishedBilling::default()).expect("serialise"),
            "{}",
            "a node that sets nothing is written as nothing"
        );
    }

    /// ADR-0218: no store must print a check before payment until it says so, and a value that is
    /// not on or off reads as off rather than refusing the node.
    #[test]
    fn a_check_before_payment_is_off_until_a_store_turns_it_on() {
        for off in [
            "{}",
            r#"{ "check_before_payment": false }"#,
            r#"{ "check_before_payment": "yes" }"#,
            r#"{ "check_before_payment": null }"#,
        ] {
            assert!(!node(off).check_before_payment(), "{off}");
        }
        let on = node(r#"{ "check_before_payment": true }"#);
        assert!(on.check_before_payment());
        assert_eq!(
            serde_json::to_value(&on).expect("serialise"),
            serde_json::json!({ "check_before_payment": true })
        );
    }

    /// ADR-0220: a bill may be paid in parts until a store says otherwise.
    #[test]
    fn part_payments_are_on_until_a_store_turns_them_off() {
        for on in [
            "{}",
            r#"{ "part_payments": true }"#,
            r#"{ "part_payments": 1 }"#,
        ] {
            assert!(node(on).part_payments(), "{on}");
        }
        assert!(!node(r#"{ "part_payments": false }"#).part_payments());
    }

    /// ADR-0219: a hundred times the price until a store says otherwise, and a value outside one to
    /// a hundred, or not a whole number, reads as the default rather than refusing the node.
    #[test]
    fn a_price_override_is_bounded_at_a_hundred_times_until_a_store_narrows_it() {
        for unset in [
            "{}",
            r#"{ "price_override_max_multiple": 0 }"#,
            r#"{ "price_override_max_multiple": 101 }"#,
            r#"{ "price_override_max_multiple": "3" }"#,
            r#"{ "price_override_max_multiple": 2.5 }"#,
        ] {
            assert_eq!(node(unset).price_override_max_multiple(), 100, "{unset}");
        }
        assert_eq!(
            node(r#"{ "price_override_max_multiple": 3 }"#).price_override_max_multiple(),
            3
        );
    }

    #[test]
    fn a_store_may_narrow_the_window_to_the_shift() {
        let shift = node(r#"{ "settled_void_window": "SETTLED_VOID_WINDOW_SHIFT" }"#);
        assert_eq!(shift.settled_void_window(), SettledVoidWindow::Shift);
        assert_eq!(
            serde_json::to_value(&shift).expect("serialise"),
            serde_json::json!({ "settled_void_window": "SETTLED_VOID_WINDOW_SHIFT" })
        );
    }

    #[test]
    fn a_token_from_a_newer_release_is_written_back_as_it_came() {
        let newer = node(r#"{ "settled_void_window": "SETTLED_VOID_WINDOW_WEEK" }"#);
        assert_eq!(
            serde_json::to_value(&newer).expect("serialise"),
            serde_json::json!({ "settled_void_window": "SETTLED_VOID_WINDOW_WEEK" })
        );
    }
}
