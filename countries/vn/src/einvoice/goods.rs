// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How a combo appears as goods rows on a Vietnamese e-invoice
//! ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decision 8, `CONFORMANCE.md` R25).
//!
//! **The safe default, pending legal confirmation.** One goods row per combo, at the combo's price,
//! whenever every part it was taxed in carries the same rate. That is always so under today's VN
//! table, and always under `COMBO_TAX_MODE_COMBO_ITEM_RATE`, whose one part is the whole combo, so no
//! invoice changes. Only when the parts' rates differ does it split, into one row per rate, because
//! one row cannot carry two rates. Whether a combo must list a row per component is for legal to
//! confirm (R25), so the layout is the store's `einvoice.combo_rows`
//! ([ADR-0298](../../../../docs/adr/0298-the-receipts-modifier-rows-and-the-e-invoices-combo-rows-are-settings-until-legal-answers.md)
//! decision 2), and once legal rules this pack forbids the other value.

use pos_country::{CountryModule, SettingDefaultValue};
use pos_proto::einvoice::EInvoiceComboRows;
use pos_proto::wire_enum::WireEnum;

/// One part a combo line was taxed in: a component's share under
/// `COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE`, or the whole line under
/// `COMBO_TAX_MODE_COMBO_ITEM_RATE` (the line event's `tax_parts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaxedPart<'a> {
    /// The component's name as the line recorded it (the combo's own name for a whole-line part).
    pub description: &'a str,
    /// The amount taxed, in đồng, as the line's prices state it.
    pub amount_minor: i64,
    /// The part's rate, in basis points.
    pub rate_basis_points: u32,
}

/// One goods row (dòng hàng hóa) the invoice carries for a combo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoodsRow {
    /// What the row shows: the combo's name, followed by its components' names in brackets
    /// where the combo is split across rates.
    pub description: String,
    /// The amount, in đồng: the combo's price, or the parts at this row's rate. The rows sum to
    /// the combo's price.
    pub amount_minor: i64,
    /// The row's rate, in basis points.
    pub rate_basis_points: u32,
}

/// The goods rows for one combo line named `combo_name`, taxed in `parts`, laid out as the
/// store's `einvoice.combo_rows` says (ADR-0298 decision 2):
///
/// - [`EInvoiceComboRows::OneRowWhenRatesMatch`] (the default): one row when every part carries
///   one rate, otherwise one row per rate in the order the rates first appear;
/// - [`EInvoiceComboRows::RowPerComponent`]: one row per part, in the parts' order.
///
/// A value this pack forbids is never applied: it reads as the other one (decision 4). One part
/// (a combo taxed whole at its own rate) is one row under either value. A combo with no part gives
/// no row; the caller passes the combo's own line as one part.
///
/// The rows always sum to the parts' sum, which is the combo's price.
#[must_use]
pub fn combo_goods_rows(
    combo_name: &str,
    parts: &[TaxedPart<'_>],
    combo_rows: EInvoiceComboRows,
) -> Vec<GoodsRow> {
    if effective(combo_rows, forbidden) == EInvoiceComboRows::RowPerComponent && parts.len() > 1 {
        return parts
            .iter()
            .map(|part| GoodsRow {
                description: format!("{combo_name} ({})", part.description),
                amount_minor: part.amount_minor,
                rate_basis_points: part.rate_basis_points,
            })
            .collect();
    }
    let mut rates: Vec<u32> = Vec::new();
    for part in parts {
        if !rates.contains(&part.rate_basis_points) {
            rates.push(part.rate_basis_points);
        }
    }
    if let [rate] = rates.as_slice() {
        return vec![GoodsRow {
            description: combo_name.to_owned(),
            amount_minor: parts.iter().map(|part| part.amount_minor).sum(),
            rate_basis_points: *rate,
        }];
    }
    rates
        .iter()
        .map(|rate| {
            let at_rate: Vec<&TaxedPart<'_>> = parts
                .iter()
                .filter(|part| part.rate_basis_points == *rate)
                .collect();
            let names: Vec<&str> = at_rate.iter().map(|part| part.description).collect();
            GoodsRow {
                description: format!("{combo_name} ({})", names.join(", ")),
                amount_minor: at_rate.iter().map(|part| part.amount_minor).sum(),
                rate_basis_points: *rate,
            }
        })
        .collect()
}

/// `combo_rows` as this pack applies it: absent or unspecified reads as the default, and a value
/// `forbidden` names (this pack's `forbidden_settings`, in [`combo_goods_rows`]) reads as the other value.
fn effective(
    combo_rows: EInvoiceComboRows,
    forbidden: impl Fn(EInvoiceComboRows) -> bool,
) -> EInvoiceComboRows {
    let chosen = match combo_rows {
        EInvoiceComboRows::RowPerComponent => EInvoiceComboRows::RowPerComponent,
        EInvoiceComboRows::Unspecified | EInvoiceComboRows::OneRowWhenRatesMatch => {
            EInvoiceComboRows::OneRowWhenRatesMatch
        }
    };
    if forbidden(chosen) {
        match chosen {
            EInvoiceComboRows::RowPerComponent => EInvoiceComboRows::OneRowWhenRatesMatch,
            EInvoiceComboRows::Unspecified | EInvoiceComboRows::OneRowWhenRatesMatch => {
                EInvoiceComboRows::RowPerComponent
            }
        }
    } else {
        chosen
    }
}

/// Whether this pack forbids `combo_rows` (ADR-0223 decision 3).
fn forbidden(combo_rows: EInvoiceComboRows) -> bool {
    crate::Vietnam.forbidden_settings().iter().any(|entry| {
        entry.setting_key == COMBO_ROWS_KEY
            && entry.value == SettingDefaultValue::Choice(combo_rows.as_wire())
    })
}

/// The setting [`combo_goods_rows`] reads.
const COMBO_ROWS_KEY: &str = "einvoice.combo_rows";

#[cfg(test)]
mod tests {
    use pos_proto::einvoice::EInvoiceComboRows;

    use super::{GoodsRow, TaxedPart, combo_goods_rows, effective};

    const DEFAULT: EInvoiceComboRows = EInvoiceComboRows::OneRowWhenRatesMatch;

    fn part(description: &str, amount_minor: i64, rate_basis_points: u32) -> TaxedPart<'_> {
        TaxedPart {
            description,
            amount_minor,
            rate_basis_points,
        }
    }

    /// The owner's combo (Pizza 50,000 + Coca 25,000 of a 75,000 combo), both at 8 %: one row at
    /// the combo's price, exactly today's one-row-per-line invoice.
    #[test]
    fn a_combo_whose_parts_share_a_rate_is_one_row_at_its_price() {
        let rows = combo_goods_rows(
            "Combo A",
            &[part("Pizza A", 50_000, 800), part("Coca", 25_000, 800)],
            DEFAULT,
        );
        assert_eq!(
            rows,
            vec![GoodsRow {
                description: "Combo A".to_owned(),
                amount_minor: 75_000,
                rate_basis_points: 800,
            }]
        );
    }

    #[test]
    fn a_combo_taxed_at_its_own_rate_is_one_row() {
        let rows = combo_goods_rows("Combo A", &[part("Combo A", 75_000, 1_000)], DEFAULT);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows.first()
                .map(|row| (row.amount_minor, row.rate_basis_points)),
            Some((75_000, 1_000))
        );
    }

    #[test]
    fn parts_at_two_rates_split_into_one_row_per_rate_summing_to_the_price() {
        let parts = [
            part("Pizza A", 50_000, 800),
            part("Beer", 20_000, 1_000),
            part("Salad", 5_000, 800),
        ];
        let rows = combo_goods_rows("Combo B", &parts, DEFAULT);
        assert_eq!(
            rows,
            vec![
                GoodsRow {
                    description: "Combo B (Pizza A, Salad)".to_owned(),
                    amount_minor: 55_000,
                    rate_basis_points: 800,
                },
                GoodsRow {
                    description: "Combo B (Beer)".to_owned(),
                    amount_minor: 20_000,
                    rate_basis_points: 1_000,
                },
            ]
        );
        let total: i64 = rows.iter().map(|row| row.amount_minor).sum();
        assert_eq!(total, 75_000);
    }

    #[test]
    fn no_part_gives_no_row() {
        for value in [DEFAULT, EInvoiceComboRows::RowPerComponent] {
            assert!(combo_goods_rows("Combo A", &[], value).is_empty());
        }
    }

    /// ADR-0298 decision 2: one row per component, each at its share and rate, summing to the
    /// combo's price, even where every part shares a rate.
    #[test]
    fn row_per_component_lists_each_part_at_its_share() {
        let parts = [part("Pizza A", 50_000, 800), part("Coca", 25_000, 800)];
        let rows = combo_goods_rows("Combo A", &parts, EInvoiceComboRows::RowPerComponent);
        assert_eq!(
            rows,
            vec![
                GoodsRow {
                    description: "Combo A (Pizza A)".to_owned(),
                    amount_minor: 50_000,
                    rate_basis_points: 800,
                },
                GoodsRow {
                    description: "Combo A (Coca)".to_owned(),
                    amount_minor: 25_000,
                    rate_basis_points: 800,
                },
            ]
        );
        assert_eq!(rows.iter().map(|row| row.amount_minor).sum::<i64>(), 75_000);
    }

    /// A combo taxed whole at its own rate is one part, so one row under either value.
    #[test]
    fn a_combo_taxed_whole_is_one_row_under_row_per_component() {
        let rows = combo_goods_rows(
            "Combo A",
            &[part("Combo A", 75_000, 1_000)],
            EInvoiceComboRows::RowPerComponent,
        );
        assert_eq!(
            rows,
            vec![GoodsRow {
                description: "Combo A".to_owned(),
                amount_minor: 75_000,
                rate_basis_points: 1_000,
            }]
        );
    }

    /// Unspecified reads as the default, and a value the pack forbids reads as the other one
    /// (ADR-0298 decision 4); today the pack forbids neither.
    #[test]
    fn unspecified_is_the_default_and_a_forbidden_value_is_never_applied() {
        let none = |_: EInvoiceComboRows| false;
        assert_eq!(effective(EInvoiceComboRows::Unspecified, none), DEFAULT);
        assert_eq!(
            effective(EInvoiceComboRows::RowPerComponent, none),
            EInvoiceComboRows::RowPerComponent
        );
        let one_row_forbidden = |value: EInvoiceComboRows| value == DEFAULT;
        assert_eq!(
            effective(EInvoiceComboRows::Unspecified, one_row_forbidden),
            EInvoiceComboRows::RowPerComponent
        );
        let per_component_forbidden =
            |value: EInvoiceComboRows| value == EInvoiceComboRows::RowPerComponent;
        assert_eq!(
            effective(EInvoiceComboRows::RowPerComponent, per_component_forbidden),
            DEFAULT
        );
        assert!(!super::forbidden(DEFAULT));
        assert!(!super::forbidden(EInvoiceComboRows::RowPerComponent));
    }
}
