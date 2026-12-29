// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The parts a settled bill nests in its payload: its fee lines, its tax lines and their tax
//! components (ADR-0159, ADR-0168).

use serde::{Deserialize, Serialize};

use crate::enums::SalesChannel;
use crate::fees::FeeCode;
use crate::ids::{FeeId, TaxClassId};
use crate::locale::{
    TaxComponent, TaxComponentName, TaxPoint, TaxRate, TaxRateRow, TaxRateTable, TaxRounding,
    TaxRoundingScope,
};
use crate::money::{CurrencyCode, Money};
use crate::text::DisplayName;
use crate::wire_enum::Open;

/// What a bill is computed under, recorded when it opens
/// ([ADR-0355](../../../../docs/adr/0355-a-bill-keeps-the-terms-it-opened-with.md) decision 1): a publish
/// during the meal changes none of it. Its fee rules are frozen beside it (ADR-0159).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct BillTaxTerms {
    /// The currency it is in.
    pub currency_code: CurrencyCode,
    /// The rate of each tax class on the bill's channel.
    pub tax_rates: Vec<BillTaxRate>,
    /// Whether its prices contain their tax (ADR-0104).
    pub prices_include_tax: bool,
    /// What its total is rounded to in cash, in minor units; absent for no rounding (ADR-0105).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cash_rounding_increment: Option<i64>,
    /// How each tax amount and each fee rounds (ADR-0160).
    pub tax_rounding: Open<TaxRounding>,
    /// Whether tax rounds once per class or once per rate (ADR-0226).
    pub tax_rounding_scope: Open<TaxRoundingScope>,
    /// Whether its rates may be taken again before it is paid: the store's `locale.tax_point`.
    pub tax_point: Open<TaxPoint>,
}

crate::envelope::payload_part!(BillTaxTerms {
    currency_code,
    tax_rates,
    prices_include_tax,
    cash_rounding_increment,
    tax_rounding,
    tax_rounding_scope,
    tax_point,
});

impl BillTaxTerms {
    /// The bill's rates as a table for `sales_channel`, its order's.
    #[must_use]
    pub fn rate_table(&self, sales_channel: SalesChannel) -> TaxRateTable {
        let row = |rate: &BillTaxRate| TaxRateRow {
            tax_class_id: rate.tax_class_id,
            sales_channel: Open::from_known(sales_channel),
            rate: TaxRate::from_basis_points(rate.rate_basis_points),
            components: rate
                .components
                .iter()
                .map(BillTaxRatePart::component)
                .collect(),
        };
        TaxRateTable::from_rows(self.tax_rates.iter().map(row).collect())
    }
}

/// One tax class's rate, as a bill freezes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct BillTaxRate {
    /// The class.
    pub tax_class_id: TaxClassId,
    /// Its rate, in basis points.
    pub rate_basis_points: u32,
    /// The named parts of that rate, where the country prints them (ADR-0104). Left out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<BillTaxRatePart>,
}

impl BillTaxRate {
    /// The rates of `table` on `sales_channel`: the first row of each class, which is the one that taxes
    /// it. A row with a part whose name is no token keeps no parts, as a settled bill records none
    /// (ADR-0168 decision 2).
    #[must_use]
    pub fn on_channel(table: &TaxRateTable, sales_channel: SalesChannel) -> Vec<Self> {
        let mut rates: Vec<Self> = Vec::new();
        for row in table.rows() {
            let taxes = row.sales_channel.known() == sales_channel
                && !row.sales_channel.is_unrecognised()
                && !rates
                    .iter()
                    .any(|rate| rate.tax_class_id == row.tax_class_id);
            if taxes {
                let parts = row.components.iter().map(BillTaxRatePart::of);
                rates.push(Self {
                    tax_class_id: row.tax_class_id,
                    rate_basis_points: row.rate.basis_points(),
                    components: parts.collect::<Option<Vec<_>>>().unwrap_or_default(),
                });
            }
        }
        rates
    }
}

crate::envelope::payload_part!(BillTaxRate {
    tax_class_id,
    rate_basis_points,
    components,
});

/// One named part of a frozen rate: `CGST` at 9 %.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct BillTaxRatePart {
    /// What the invoice calls it.
    pub name: TaxComponentName,
    /// Its share of the rate, in basis points.
    pub rate_basis_points: u32,
}

impl BillTaxRatePart {
    fn of(component: &TaxComponent) -> Option<Self> {
        Some(Self {
            name: TaxComponentName::new(&component.name).ok()?,
            rate_basis_points: component.rate.basis_points(),
        })
    }

    fn component(&self) -> TaxComponent {
        TaxComponent::new(
            self.name.as_str(),
            TaxRate::from_basis_points(self.rate_basis_points),
        )
    }
}

crate::envelope::payload_part!(BillTaxRatePart {
    name,
    rate_basis_points,
});

/// One fee as a settled bill records it
/// ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md) decision 4): which fee, under
/// which code and name, what it charged, and the tax on it.
///
/// The name is the rule's own as the bill froze it, so a copy of the receipt prints what the
/// original did after the fee is renamed, as a line's name does (ADR-0129, ADR-0144). No event
/// carries a translation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct BillFeeLine {
    /// The fee rule that charged it.
    pub fee_id: FeeId,
    /// The rule's code, what a report groups fees by.
    pub code: FeeCode,
    /// The rule's own name, as the bill froze it.
    pub display_name: DisplayName,
    /// What it charged.
    pub amount: Money,
    /// The tax on it: its part of the tax of every class it is taxed at. Zero for a fee that is
    /// not taxed.
    pub tax: Money,
    /// That tax by component
    /// ([ADR-0168](../../../../docs/adr/0168-a-settled-bill-records-its-tax-components.md) decision 3):
    /// the tax on each of its class shares split as that class's tax line is, then summed by name
    /// and rate, so they sum to `tax`.
    ///
    /// Left out when empty, and absent is not zero: it reads as *not split*, which is every fee
    /// charged before this field existed and every fee taxed at rates with no components. A
    /// reader that meets a name it cannot read takes the fee as not split too, and still reads the
    /// bill.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "read_components"
    )]
    pub tax_components: Vec<BillTaxComponent>,
}

// The personal-data barrier for a part of a payload, field by field, and its fields in the snapshot.
crate::envelope::payload_part!(BillFeeLine {
    fee_id,
    code,
    display_name,
    amount,
    tax,
    tax_components,
});

/// One class's tax as a settled bill records it (ADR-0159 decision 4, roadmap-v3 B4.1): the base,
/// the rate and the tax, which rounded once on that whole base (ADR-0028), and that tax by component
/// where the rate has components (ADR-0104, ADR-0168).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct BillTaxLine {
    /// The class.
    pub tax_class_id: TaxClassId,
    /// The base the rate was applied to: the lines after discounts and comps, plus every charge
    /// taxed at this class.
    pub taxable_base: Money,
    /// The rate in force, in basis points.
    pub rate_basis_points: u32,
    /// The class's tax.
    pub tax: Money,
    /// That tax by component, in the order the `tax` node lists them
    /// ([ADR-0168](../../../../docs/adr/0168-a-settled-bill-records-its-tax-components.md) decision 3):
    /// allocated by their rates and summing exactly to `tax`, with the residual on the last, as
    /// ADR-0104 splits it.
    ///
    /// Left out when empty, and absent is not zero: it reads as *not split*, which is every bill
    /// settled before this field existed and every rate with no components, as in Vietnam and Japan.
    /// A reader that meets a name it cannot read takes the line as not split too, and still reads
    /// the bill.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "read_components"
    )]
    pub components: Vec<BillTaxComponent>,
}

// The personal-data barrier for a part of a payload, field by field, and its fields in the snapshot.
crate::envelope::payload_part!(BillTaxLine {
    tax_class_id,
    taxable_base,
    rate_basis_points,
    tax,
    components,
});

/// One named part of a settled tax line's tax, or of a fee's
/// ([ADR-0168](../../../../docs/adr/0168-a-settled-bill-records-its-tax-components.md) decision 3):
/// `CGST` at 9 % and the tax it accounts for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct BillTaxComponent {
    /// The component, as the `tax` node names it.
    pub name: TaxComponentName,
    /// Its part of the rate, in basis points.
    pub rate_basis_points: u32,
    /// Its part of the tax.
    pub tax: Money,
}

// The personal-data barrier for a part of a payload, field by field, and its fields in the snapshot.
crate::envelope::payload_part!(BillTaxComponent {
    name,
    rate_basis_points,
    tax,
});

/// Reads a line's components, all of them or none: a list with a name that is not a
/// [`TaxComponentName`] reads as empty, *not split*, and never as part of a split.
///
/// Lenient where [`TaxComponentName`] alone is strict, so a token a later release widens costs an
/// older reader the breakdown and not the bill: a settle it could not decode would leave the
/// cloud's rollup without the bill's revenue. Every other field reads as strictly as before.
fn read_components<'de, D>(deserializer: D) -> Result<Vec<BillTaxComponent>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    /// A component as the wire carries it. Its name is text only until it is checked, and a name
    /// that fails the check is dropped with the list.
    #[derive(Deserialize)]
    struct Unchecked {
        name: String,
        rate_basis_points: u32,
        tax: Money,
    }

    let unchecked = Vec::<Unchecked>::deserialize(deserializer)?;
    Ok(unchecked
        .into_iter()
        .map(|component| {
            TaxComponentName::new(&component.name).map(|name| BillTaxComponent {
                name,
                rate_basis_points: component.rate_basis_points,
                tax: component.tax,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or_default())
}
