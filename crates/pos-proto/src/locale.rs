// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Locale packs: what a country's law fixes.
//!
//! # Why these types are here and not in `pos-country`
//!
//! Two reasons, and either alone would be enough.
//!
//! `pos-core` computes tax, so it needs to read a rate table — and `pos-core` must not depend on
//! `pos-ports` or on anything downstream of it
//! ([ADR-0013](../../../docs/adr/0013-async-strategy.md)). `pos-proto` is the only crate both
//! siblings share.
//!
//! And a locale pack crosses the wire: the cloud publishes it to stores inside the configuration
//! tree, so it needs the same forward-compatible serialisation as everything else here.
//!
//! # Country module or configuration?
//!
//! [ADR-0027](../../../docs/adr/0027-country-modules.md) draws the line: **the country module ships
//! what the law says, and configuration overrides it.** A [`LocalePack`] is the default a fresh
//! store is correct with before anybody has typed a rate table. `store.tax.tax_class_rates`
//! overrides it, because a store may sit in a special economic zone, and because a legislative
//! change can land before a release ships — an operator must be able to correct a rate without
//! waiting for a build.
//!
//! Note what is deliberately **absent**: the store's timezone. Indonesia spans three and the United
//! States spans six, so a country-level timezone would be wrong exactly where it mattered.

use core::fmt;

use serde::{Deserialize, Serialize};

use crate::enums::SalesChannel;
use crate::ids::TaxClassId;
use crate::money::{CurrencyCode, Rounding};
use crate::wire_enum;
use crate::wire_enum::{Open, is_absent};

/// An ISO 3166-1 alpha-2 country code, upper-case.
///
/// Two bytes rather than a string: it is a fixed-width code, it appears in a hostname
/// ([ADR-0011](../../../docs/adr/0011-country-in-hostname.md)), and validating it here means no
/// later stage has to wonder whether `"Vietnam"` or `"vnm"` might turn up.
///
/// `ZZ` is CLDR's unknown region and is used by the reference country module, so it can never
/// collide with a real country.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CountryCode([u8; 2]);

/// Why a country code was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountryCodeError {
    /// Not exactly two bytes.
    Length,
    /// Contained something other than an ASCII letter.
    NotAlphabetic,
}

impl fmt::Display for CountryCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Length => "a country code is two letters",
            Self::NotAlphabetic => "a country code is ASCII letters only",
        })
    }
}

impl core::error::Error for CountryCodeError {}

impl CountryCode {
    /// Vietnam, the first country deployed.
    pub const VN: Self = Self([b'V', b'N']);
    /// Japan, the worked example for channel-keyed tax in `docs/pos-spec.md` §5.
    pub const JP: Self = Self([b'J', b'P']);
    /// India, the worked example for multi-component tax in
    /// [ADR-0104](../../../docs/adr/0104-multi-component-and-inclusive-tax.md).
    pub const IN: Self = Self([b'I', b'N']);
    /// CLDR's unknown region, used by the reference country module.
    pub const ZZ: Self = Self([b'Z', b'Z']);

    /// Validates and wraps a code, accepting either case and storing upper-case.
    ///
    /// Case-insensitive on input because `countries/vn/` is lower-case on disk while the code is
    /// upper-case by the standard, and a framework that made a forker care about that difference
    /// would be creating work rather than removing it.
    ///
    /// # Errors
    ///
    /// [`CountryCodeError`] if the input is not two ASCII letters.
    pub fn parse(code: &str) -> Result<Self, CountryCodeError> {
        let bytes = code.as_bytes();
        let [first, second] = bytes else {
            return Err(CountryCodeError::Length);
        };
        if !first.is_ascii_alphabetic() || !second.is_ascii_alphabetic() {
            return Err(CountryCodeError::NotAlphabetic);
        }
        Ok(Self([
            first.to_ascii_uppercase(),
            second.to_ascii_uppercase(),
        ]))
    }

    /// The code as upper-case text, for a hostname label or a log field.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // The bytes are ASCII letters by construction, so this cannot fail. Written as a fallible
        // conversion with a fallback rather than an `expect`, because the backbone crates are
        // compiled with `-F clippy::expect_used` and a total function is better than an exemption.
        core::str::from_utf8(&self.0).unwrap_or("ZZ")
    }

    /// The code as lower-case, which is how it appears on disk and in a hostname.
    #[must_use]
    pub fn as_directory(&self) -> String {
        self.as_str().to_ascii_lowercase()
    }
}

impl fmt::Display for CountryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for CountryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CountryCode({})", self.as_str())
    }
}

impl Serialize for CountryCode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CountryCode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'_, str>>::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// A tax rate in basis points: one hundredth of one percent.
///
/// Integer, because `clippy.toml` bans floating point workspace-wide and because a rate rendered as
/// `0.09999999` on a legal document is a conversation with an auditor. 10% is `1000`, Japan's
/// reduced 8% is `800`, and a tenth of a percent is expressible.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct TaxRate {
    basis_points: u32,
}

impl TaxRate {
    /// No tax.
    pub const ZERO: Self = Self { basis_points: 0 };

    /// A rate from basis points.
    #[must_use]
    pub const fn from_basis_points(basis_points: u32) -> Self {
        Self { basis_points }
    }

    /// A whole-percent rate, for the common case.
    #[must_use]
    pub const fn from_percent(percent: u32) -> Self {
        Self {
            basis_points: percent.saturating_mul(100),
        }
    }

    /// The rate in basis points.
    #[must_use]
    pub const fn basis_points(self) -> u32 {
        self.basis_points
    }

    /// The rate as a ratio, for arithmetic against [`crate::Money`].
    ///
    /// Returned as a [`Ratio`](crate::money::Ratio) rather than applied here, so that all money
    /// arithmetic keeps going through the one rounding primitive in `pos_proto::money` instead of a
    /// second implementation growing in this module.
    #[must_use]
    pub const fn as_ratio(self) -> crate::money::Ratio {
        // 10_000 is never zero, so the NonZeroI64 construction below cannot fail. Written with a
        // fallback rather than an `expect` for the reason given on `CountryCode::as_str`.
        match core::num::NonZeroI64::new(10_000) {
            Some(denominator) => crate::money::Ratio::new(self.basis_points as i64, denominator),
            None => crate::money::Ratio::new(0, core::num::NonZeroI64::MIN),
        }
    }
}

impl fmt::Display for TaxRate {
    /// Renders as a percentage with two decimal places, without floating point.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{:02}%",
            self.basis_points / 100,
            self.basis_points % 100
        )
    }
}

impl fmt::Debug for TaxRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TaxRate({self})")
    }
}

/// One named part of a tax rate, for a country whose invoice must print the parts.
///
/// India is the case this exists for: an intra-state sale charged 18 % GST prints **CGST 9 % and
/// SGST 9 % on separate lines**, because the two halves go to different governments. Printing the
/// sum is not a terser rendering of the same fact — it is not a valid invoice
/// ([ADR-0104](../../../docs/adr/0104-multi-component-and-inclusive-tax.md)).
///
/// The name is the `tax` node's data, not an enum: the framework cannot know every jurisdiction's
/// label, and a closed set would make each new country a code change, which is the thing country
/// packs exist to avoid. It is text on the wire, and a sound table names each component with a
/// [`TaxComponentName`] token, which [`TaxRateTable::rows_with_untokened_components`] checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct TaxComponent {
    /// What the invoice calls it — `CGST`, `SGST`, `IGST`, `TVA`: a [`TaxComponentName`] in a
    /// sound table.
    pub name: String,
    /// This part's share of the row's rate. The parts must sum to the row's `rate`.
    pub rate: TaxRate,
}

impl TaxComponent {
    /// A named component at a rate.
    #[must_use]
    pub fn new(name: impl Into<String>, rate: TaxRate) -> Self {
        Self {
            name: name.into(),
            rate,
        }
    }
}

/// A tax component's name as a bill records it: two to eight upper-case ASCII letters and digits,
/// starting with a letter, such as `CGST`, `SGST`, `UTGST`, `IGST` or `CESS`
/// ([ADR-0168](../../../docs/adr/0168-a-settled-bill-records-its-tax-components.md) decision 1).
///
/// Built only through [`Self::new`], and refused on deserialise when it fails the check. A settled
/// bill's line reads such a name as *not split* rather than refusing the bill
/// ([`crate::events::BillTaxLine::components`]). A country that prints other words maps the token
/// to them in its pack.
///
/// The personal-data barrier admits it to an event payload ([`crate::pii`]): it names a tax, and
/// eight characters with no space, `@` or lower case cannot carry a person's name, an e-mail or a
/// phone number. It comes from the `tax` node an operator authors, never from a till's input.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct TaxComponentName(Box<str>);

/// Why a tax component's name is not a [`TaxComponentName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaxComponentNameError;

impl fmt::Display for TaxComponentNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "a tax component's name is two to eight upper-case letters and digits, starting with \
             a letter",
        )
    }
}

impl core::error::Error for TaxComponentNameError {}

impl TaxComponentName {
    /// Checks and wraps a name. Nothing is trimmed or upper-cased, so a name is recorded as the
    /// table spells it or not at all.
    ///
    /// # Errors
    ///
    /// [`TaxComponentNameError`] unless `name` is two to eight upper-case ASCII letters and digits,
    /// starting with a letter.
    pub fn new(name: &str) -> Result<Self, TaxComponentNameError> {
        let bytes = name.as_bytes();
        let token = (2..=8).contains(&bytes.len())
            && bytes.first().is_some_and(u8::is_ascii_uppercase)
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
        if token {
            Ok(Self(name.into()))
        } else {
            Err(TaxComponentNameError)
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TaxComponentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for TaxComponentName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::string_value::deserialize(deserializer, "a tax component's name", Self::new)
    }
}

/// One row of a tax rate table.
///
/// A list of rows rather than a nested map, because it has to survive JSON round-tripping in the
/// configuration tree, and because `docs/adr/0010-naming-standard.md` wants a shape a person can
/// read in a diff. A map keyed by a composite would serialise as a stringified tuple.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct TaxRateRow {
    /// Which class of item.
    pub tax_class_id: TaxClassId,
    /// Which channel. `Open`, so a rate table published by a newer cloud that has learned a channel
    /// this build has not does not fail to deserialise.
    pub sales_channel: Open<SalesChannel>,
    /// The rate in force. Stays the authority on what the guest pays, whatever the components say.
    pub rate: TaxRate,
    /// How that rate is broken out on the invoice, when a country requires it.
    ///
    /// Empty for Vietnam and Japan, which print one rate and always did — so a country pays for this
    /// only if it needs it. `#[serde(default)]` is what makes the field additive on the wire in both
    /// directions: an older edge reading a newer publish ignores the key and still charges `rate`,
    /// which is the correct total, and a newer edge reading an older publish sees an empty list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<TaxComponent>,
}

/// Tax rates, keyed by item class and sales channel.
///
/// The channel dimension is why this is a table rather than a rate. `docs/pos-spec.md` §5's worked
/// example is Japan: the same item is 8% takeaway and 10% dine-in. Vietnam v1 populates one class at
/// one rate, which is a *special case* of this table rather than a different model — and having both
/// dimensions from day one is what avoids a migration across every order line ever written.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct TaxRateTable {
    rows: Vec<TaxRateRow>,
}

impl TaxRateTable {
    /// An empty table.
    #[must_use]
    pub const fn new() -> Self {
        Self { rows: Vec::new() }
    }

    /// A table from rows.
    #[must_use]
    pub const fn from_rows(rows: Vec<TaxRateRow>) -> Self {
        Self { rows }
    }

    /// Adds a row.
    #[must_use]
    pub fn with(
        mut self,
        tax_class_id: TaxClassId,
        sales_channel: SalesChannel,
        rate: TaxRate,
    ) -> Self {
        self.rows.push(TaxRateRow {
            tax_class_id,
            sales_channel: Open::from_known(sales_channel),
            rate,
            components: Vec::new(),
        });
        self
    }

    /// Adds a row whose rate prints as named components.
    ///
    /// The components are not validated here — a builder that refused would have to return a
    /// `Result` and every existing call site is infallible. [`Self::unbalanced_rows`] and
    /// [`Self::rows_with_untokened_components`] are the checks, run where a table is authored or
    /// applied, so a bad table is refused with a message naming the row rather than rejected one
    /// call at a time.
    #[must_use]
    pub fn with_components(
        mut self,
        tax_class_id: TaxClassId,
        sales_channel: SalesChannel,
        rate: TaxRate,
        components: Vec<TaxComponent>,
    ) -> Self {
        self.rows.push(TaxRateRow {
            tax_class_id,
            sales_channel: Open::from_known(sales_channel),
            rate,
            components,
        });
        self
    }

    /// Every row.
    #[must_use]
    pub fn rows(&self) -> &[TaxRateRow] {
        &self.rows
    }

    /// The rate for a class on a channel.
    ///
    /// Returns `None` rather than falling back to zero when there is no row. That is deliberate and
    /// it is the important decision in this type: a missing rate is a **configuration error**, and
    /// silently charging no tax on an item nobody classified is the kind of bug that is discovered
    /// by a tax audit rather than by a test. The caller decides — refuse the sale, or use a
    /// documented default — and either way it is a visible choice.
    #[must_use]
    pub fn rate_for(
        &self,
        tax_class_id: TaxClassId,
        sales_channel: SalesChannel,
    ) -> Option<TaxRate> {
        self.rows
            .iter()
            .find(|row| {
                row.tax_class_id == tax_class_id
                    && row.sales_channel.known() == sales_channel
                    && !row.sales_channel.is_unrecognised()
            })
            .map(|row| row.rate)
    }

    /// The components for a class on a channel, empty when the row prints one rate.
    ///
    /// Separate from [`Self::rate_for`] rather than returned beside it, because the two answer
    /// different questions and only one of them can stop a sale: a missing *rate* is a refusal, a
    /// missing *breakdown* is the ordinary case in most of the world.
    #[must_use]
    pub fn components_for(
        &self,
        tax_class_id: TaxClassId,
        sales_channel: SalesChannel,
    ) -> &[TaxComponent] {
        self.rows
            .iter()
            .find(|row| {
                row.tax_class_id == tax_class_id
                    && row.sales_channel.known() == sales_channel
                    && !row.sales_channel.is_unrecognised()
            })
            .map_or(&[], |row| row.components.as_slice())
    }

    /// Rows whose components do not sum to their own rate.
    ///
    /// The invariant ADR-0104 rests on. A row that fails it would print an invoice whose parts do
    /// not add up to the tax charged — which is the one way this feature can produce a document an
    /// auditor rejects, so it is checked rather than assumed. An empty component list always passes:
    /// it is "no breakdown", not "a breakdown summing to zero".
    ///
    /// Returns the offending rows so a refusal can name them; empty means the table is sound.
    #[must_use]
    pub fn unbalanced_rows(&self) -> Vec<&TaxRateRow> {
        self.rows
            .iter()
            .filter(|row| {
                !row.components.is_empty()
                    && row
                        .components
                        .iter()
                        .map(|component| u64::from(component.rate.basis_points()))
                        .sum::<u64>()
                        != u64::from(row.rate.basis_points())
            })
            .collect()
    }

    /// Rows with a component whose name is not a [`TaxComponentName`]
    /// ([ADR-0168](../../../docs/adr/0168-a-settled-bill-records-its-tax-components.md) decision 2).
    ///
    /// A settled bill records a component only under a token, so such a row's tax cannot be
    /// recorded by component. The check for where a table is authored or applied, beside
    /// [`Self::unbalanced_rows`], so [`TaxComponent::new`] stays infallible. A row with no
    /// components passes: it names nothing.
    ///
    /// Returns the offending rows so a refusal can name them; empty means every name is a token.
    #[must_use]
    pub fn rows_with_untokened_components(&self) -> Vec<&TaxRateRow> {
        self.rows
            .iter()
            .filter(|row| {
                row.components
                    .iter()
                    .any(|component| TaxComponentName::new(&component.name).is_err())
            })
            .collect()
    }

    /// Whether the table says anything at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// How a country writes numbers.
///
/// Held as separators rather than as a format string, because a format string is a small language
/// and every small language eventually needs an escape rule. Grouping is *digits per group* so that
/// India's 2-2-3 lakh grouping is expressible later by widening this field rather than by replacing
/// the type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct NumberFormat {
    /// Between the integer and fractional parts. `.` in Vietnam and Japan, `,` in much of Europe.
    pub decimal_separator: char,
    /// Between groups of digits. `.` in Vietnam, `,` in Japan.
    pub group_separator: char,
    /// Digits per group, counting from the decimal separator.
    pub digits_per_group: u8,
    /// The symbol the currency is written with, such as `₫`
    /// ([ADR-0322](../../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)).
    /// `None` means the pack chose no symbol, and money is written with the ISO code before the
    /// amount and a space. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub currency_symbol: Option<String>,
    /// Where [`Self::currency_symbol`] goes. Read it through [`NumberFormat::symbol_placement`],
    /// which says what a front end draws. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub symbol_position: Open<SymbolPosition>,
}

impl Default for NumberFormat {
    fn default() -> Self {
        Self {
            decimal_separator: '.',
            group_separator: ',',
            digits_per_group: 3,
            currency_symbol: None,
            symbol_position: Open::from_known(SymbolPosition::Unspecified),
        }
    }
}

impl NumberFormat {
    /// The symbol and where it goes, or `None` when money is written with the ISO code before the
    /// amount and a space: the never-blank fallback of ADR-0322 decision 3.
    ///
    /// Both halves are needed. A symbol with no known position, or a position with no symbol,
    /// reads as the fallback rather than as a guess, so a value from a newer release never places a
    /// symbol somewhere this build does not understand.
    #[must_use]
    pub fn symbol_placement(&self) -> Option<(&str, SymbolPosition)> {
        let symbol = self.currency_symbol.as_deref()?;
        match self.symbol_position.known() {
            SymbolPosition::Unspecified => None,
            position @ (SymbolPosition::Before
            | SymbolPosition::BeforeSpaced
            | SymbolPosition::After
            | SymbolPosition::AfterSpaced) => Some((symbol, position)),
        }
    }
}

wire_enum! {
    /// Where a currency symbol is written relative to the amount
    /// ([ADR-0322](../../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)).
    /// `SYMBOL_POSITION_UNSPECIFIED` means no symbol: the ISO code goes before the amount with a
    /// space.
    SymbolPosition, prefix = "SYMBOL_POSITION";
    /// Directly before the amount: `$1,000`.
    Before = "BEFORE",
    /// Before the amount with a space: `Rs 1,000`.
    BeforeSpaced = "BEFORE_SPACED",
    /// Directly after the amount: `49.000₫`.
    After = "AFTER",
    /// After the amount with a space: `1.000 €`.
    AfterSpaced = "AFTER_SPACED",
}

/// Everything a country's law and locale fix, as a default a fresh store is correct with.
///
/// Published to stores inside the configuration tree, so it is versioned and overridable — see
/// [ADR-0027](../../../docs/adr/0027-country-modules.md) for which half of each pair belongs here
/// and which belongs to configuration.
///
/// No `deny_unknown_fields`, deliberately, and for the same reason as the event envelope: a store
/// running an older build must apply a locale pack carrying a field it does not understand rather
/// than refusing it, because a store that will not accept configuration is a store that has stopped
/// being manageable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct LocalePack {
    /// Which country.
    pub country_code: CountryCode,
    /// The currency its law denominates in.
    pub currency_code: CurrencyCode,
    /// How many decimal places that currency has: `0` for the đồng and the yen, `2` for the paisa
    /// and the cent ([ADR-0134](../../../docs/adr/0134-a-currency-says-how-many-decimals-it-has.md)).
    ///
    /// Money is an integer in the minor unit and floating point is banned at every layer
    /// (`docs/naming-and-api.md` §4), so this is the one fact that turns that integer back into
    /// something a person reads — and the one fact nothing in this tree used to hold. It was a
    /// three-row table in the front end ending in `?? 0`, which is right for the đồng and the yen
    /// and silently wrong for the rupee: ₹261.45 drew as `INR 26,145`, a cashier typing a discount
    /// was out by a hundred, and the receipt printed raw paise.
    ///
    /// **Required, not defaulted.** A default here would be the same defect one layer down: a
    /// country that forgot to say would be given a zero that is indistinguishable from a real
    /// answer. Required means a pack that omits it does not compile, which is a stronger gate than
    /// any check and needs no check at all. The *wire* copy is optional, because a cloud that
    /// predates the field must still publish a locale node an edge can apply — a different
    /// obligation, in a different type.
    pub currency_exponent: u8,
    /// The default tax rate table. Overridable per store by `store.tax.tax_class_rates`.
    pub tax_rate_table: TaxRateTable,
    /// How numbers are written.
    pub number_format: NumberFormat,
    /// The `en`-relative language a fresh store starts in, as a BCP 47 tag.
    ///
    /// `en` is always present as a fallback (`docs/pos-spec.md` §9), so this names the *preferred*
    /// language rather than the only one.
    pub default_language: crate::text::TranslationKey,
    /// How long personal data is kept by default, in days.
    ///
    /// A default and not a determination: `docs/pos-spec.md` §11 is explicit that the framework
    /// makes no legal judgement and the operator is the data controller. Vietnam's PDPD
    /// (Decree 13/2023) and the GDPR both put that duty on the operator, so this is a starting value
    /// somebody must confirm — not a compliance claim the framework is making on their behalf.
    pub default_retention_days: u16,
    /// Whether this country's menu prices already contain their tax
    /// ([ADR-0104](../../../docs/adr/0104-multi-component-and-inclusive-tax.md)).
    ///
    /// Japan quotes 税込 and India quotes MRP; Vietnam quotes exclusive. The store's `locale` node
    /// still overrides it — this is what a fresh store in the country is correct with, so nobody
    /// provisioning the fortieth Japanese shop has to remember the box.
    #[serde(default)]
    pub prices_include_tax: bool,
    /// What the grand total is rounded to in cash, in minor units, or `None` for no rounding.
    ///
    /// A fact about the country's **coinage**, not about its tax: India rounds to the rupee because
    /// no smaller coin settles the difference, Vietnam to the thousand đồng because that is the
    /// smallest note, and Japan not at all because the 1-yen coin circulates. Applied once to the
    /// grand total and materialised as [`crate::Money`] on an explicit receipt line, so the bill
    /// still reconciles.
    #[serde(default)]
    pub cash_rounding_increment: Option<i64>,
    /// The notes a guest hands over, ascending, in minor units — the till's quick-cash keys.
    ///
    /// Empty is a legitimate answer and means "offer the exact amount only": an unhelpful key on a
    /// till is worse than no key, and a country nobody has filled in should not have amounts guessed
    /// for it. Notes rather than coins, because a coin is not a key a cashier presses.
    #[serde(default)]
    pub cash_denominations: Vec<i64>,
    /// Every note and coin in use, ascending, in minor units — the rows a till counts a drawer by
    /// ([ADR-0186](../../../docs/adr/0186-a-drawer-is-counted-by-denomination.md)).
    ///
    /// Separate from [`Self::cash_denominations`], which keeps its job as the Pay screen's quick
    /// keys: a count needs the coins and the small notes a guest never hands over. A store's
    /// `locale` node overrides it. Empty means no counter, and the till keeps its single amount
    /// field.
    #[serde(default)]
    pub cash_count_denominations: Vec<i64>,
}

wire_enum! {
    /// Whether a bill's tax rounds once per tax class or once per rate
    /// ([ADR-0226](../../../docs/adr/0226-a-japanese-receipt-is-a-qualified-invoice.md) decision 1).
    ///
    /// A country's law, from its pack: Japan's qualified invoice rounds the consumption tax once per
    /// rate per invoice, so two classes at 10 % make one rounding, not two. Every other country rounds
    /// per class (ADR-0028), and so does `TAX_ROUNDING_SCOPE_UNSPECIFIED`.
    TaxRoundingScope, prefix = "TAX_ROUNDING_SCOPE";
    /// Once per tax class: the framework's rule since ADR-0028.
    PerClass = "PER_CLASS",
    /// Once per rate, shared back across the classes at that rate.
    PerRate = "PER_RATE",
}

impl LocalePack {
    /// The rate for a class on a channel, from this pack's default table.
    ///
    /// A thin forward to [`TaxRateTable::rate_for`], present so a caller holding a pack does not
    /// have to reach through two fields and so the `None`-means-unconfigured rule has one place to
    /// be documented.
    #[must_use]
    pub fn rate_for(
        &self,
        tax_class_id: TaxClassId,
        sales_channel: SalesChannel,
    ) -> Option<TaxRate> {
        self.tax_rate_table.rate_for(tax_class_id, sales_channel)
    }
}

wire_enum! {
    /// How a store rounds each tax amount and each fee to the currency's minor unit
    /// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    /// decision 2, [ADR-0159](../../../docs/adr/0159-a-fee-is-configuration.md) decision 2).
    ///
    /// It rounds the tax of each tax class, the tax on a charge taxed at a class no line is in, and
    /// each fee's amount, whether prices include their tax or not; a tax line's named parts are
    /// shares of its rounded tax, so they follow it. It does not round the cash rounding of the
    /// grand total, which is a fact about the country's coins and stays half-up, nor a line's price,
    /// a campaign or a recipe's consumption, which keep their own rounding.
    TaxRounding, prefix = "TAX_ROUNDING";
    /// Half a minor unit or more rounds away from zero, and less rounds toward it: what every store
    /// did before the setting existed.
    HalfUp = "HALF_UP",
    /// The fraction of a minor unit is dropped, toward zero: how many Japanese businesses round
    /// consumption tax (切り捨て).
    Down = "DOWN",
}

impl TaxRounding {
    /// The rounding the bill's arithmetic takes for this mode: [`Rounding::HalfUp`] for
    /// [`Self::HalfUp`], and [`Rounding::TowardZero`] for [`Self::Down`].
    /// `TAX_ROUNDING_UNSPECIFIED` is half-up, the default.
    #[must_use]
    pub const fn rounding(self) -> Rounding {
        match self {
            Self::Unspecified | Self::HalfUp => Rounding::HalfUp,
            Self::Down => Rounding::TowardZero,
        }
    }
}

wire_enum! {
    /// What a combo line's tax is computed on
    /// ([ADR-0295](../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
    /// decision 1). Either way the line's price is split over its components by standalone price
    /// for cost and product mix; this only says what the bill taxes.
    ComboTaxMode, prefix = "COMBO_TAX_MODE";
    /// Each component's share is taxed at that component's own tax class (ADR-0291 decision 6):
    /// the framework default.
    AllocateByStandalonePrice = "ALLOCATE_BY_STANDALONE_PRICE",
    /// The line total is one taxable amount at the combo item's own tax class.
    ComboItemRate = "COMBO_ITEM_RATE",
}

impl ComboTaxMode {
    /// The mode a store applies: `COMBO_TAX_MODE_UNSPECIFIED` reads as the framework default,
    /// [`Self::AllocateByStandalonePrice`].
    #[must_use]
    pub const fn effective(self) -> Self {
        match self {
            Self::Unspecified | Self::AllocateByStandalonePrice => Self::AllocateByStandalonePrice,
            Self::ComboItemRate => Self::ComboItemRate,
        }
    }
}

wire_enum! {
    /// What voiding one component of a combo line does (ADR-0295 decision 9).
    ComboComponentVoid, prefix = "COMBO_COMPONENT_VOID";
    /// One component cannot be voided: the whole line is voided and re-rung. The framework default.
    Refuse = "REFUSE",
    /// The line's total drops by that component's share; the other shares stay as they were.
    RepriceWithoutComponent = "REPRICE_WITHOUT_COMPONENT",
}

impl ComboComponentVoid {
    /// The value a store applies: `COMBO_COMPONENT_VOID_UNSPECIFIED` reads as [`Self::Refuse`].
    #[must_use]
    pub const fn effective(self) -> Self {
        match self {
            Self::Unspecified | Self::Refuse => Self::Refuse,
            Self::RepriceWithoutComponent => Self::RepriceWithoutComponent,
        }
    }
}

/// The published `locale` node, as a store applies it: the store's currency, timezone, business-date
/// cutoff, tax posture, cash rounding and number format, which the cloud's locale publish writes
/// from the store's country pack ([ADR-0074](../../../docs/adr/0074-localization-and-tax.md),
/// Track M4).
///
/// **One of two views of the node.** This is the country's view, and [`LocaleSettings`] is the
/// register's, the settings the cloud writes beside these fields. They stay two types:
/// `currency_code`, `timezone` and `cutoff_hour` are required here, so a node without them, such as
/// a `locale` node carrying only settings, does not parse as this type, while [`LocaleSettings`]
/// reads any node. That refusal is load-bearing. The edge applies `prices_include_tax`,
/// `cash_rounding_increment`, `cash_denominations` and `country_language` as the node states them,
/// absent included, so a settings-only node that parsed would put a store's tax posture and cash
/// rounding back to their defaults.
///
/// Deliberately permissive: the fields are strings and plain numbers rather than domain types, so a
/// value the edge cannot use, such as a currency code that is not one, costs that field alone
/// rather than the whole node. A value of the wrong JSON type still fails the whole node. No
/// `deny_unknown_fields`, as for every published node: the cloud's own fields, `country_code` and
/// `display_language`, ride the same node, and a node carrying a field from a newer release still
/// applies. An absent optional field stays off the wire; `prices_include_tax` and
/// `cash_denominations` are written as they read, as the cloud writes them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PublishedLocale {
    /// The store's currency, as an ISO 4217 code: a string, narrowed to a [`CurrencyCode`] where it
    /// is applied, so a code that does not parse costs the currency alone.
    pub currency_code: String,
    /// How many decimal places the currency has (ADR-0134). `#[serde(default)]` because a cloud
    /// that predates the field must still publish a locale node an edge can apply, and `None` then
    /// means "leave what the session has" — not zero, which would be the very silent default that
    /// record is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency_exponent: Option<u8>,
    /// The store's IANA timezone, such as `Asia/Ho_Chi_Minh`: a string, checked against the timezone
    /// database where it is applied, so a name that is not one costs the timezone alone.
    pub timezone: String,
    /// The hour of the day the store's business date turns over, checked where it is applied.
    pub cutoff_hour: u8,
    /// Whether this store quotes tax-inclusive prices (ADR-0104). `#[serde(default)]` so a locale
    /// node published before this field existed still applies, as the exclusive posture it meant.
    #[serde(default)]
    pub prices_include_tax: bool,
    /// What the grand total is rounded to in cash, in minor units (ADR-0105). Absent means no
    /// rounding, which is what every store did before the field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cash_rounding_increment: Option<i64>,
    /// The notes the till offers as quick-cash keys, in minor units. Absent means the exact amount
    /// only, which is the front end's own fallback, so an older publish changes nothing.
    #[serde(default)]
    pub cash_denominations: Vec<i64>,
    /// The notes and coins the till counts a drawer by, ascending, in minor units (ADR-0186): the
    /// store's own list where it set one, else its country pack's. Absent or empty means no counter,
    /// and the till keeps its single amount field, as it did before the field existed. Left off the
    /// wire while empty, since empty and absent mean the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cash_count_denominations: Vec<i64>,
    /// How many days the store keeps a personal record before its own sweep scrubs it (ADR-0107).
    /// Absent leaves the session's current figure — the country pack's default — rather than zero,
    /// which would scrub a buyer the moment the invoice was printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_retention_days: Option<u16>,
    /// How this store's country writes a number
    /// ([ADR-0136](../../../docs/adr/0136-a-store-publishes-how-it-writes-numbers.md)). Absent for a
    /// cloud that predates the field, which leaves the session's own — the `en-US`-shaped default
    /// every surface used before the node could say otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number_format: Option<PublishedNumberFormat>,
    /// The language of the store's country, from the cloud's pack for it (ADR-0105), which a receipt
    /// set to `RECEIPT_LANGUAGE_COUNTRY` prints in (ADR-0160). Absent for a cloud that predates the
    /// field, and such a receipt prints in the display language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country_language: Option<String>,
}

/// A published number format, in the permissive shape the rest of [`PublishedLocale`] uses.
///
/// Separators are `String` rather than `char` and are narrowed on the way in, for the reason
/// `currency_code` is a `String` there and a [`CurrencyCode`] after: a value [`PublishedLocale`]
/// cannot deserialize takes the **whole** locale node down with it, and a store that loses its
/// currency and its timezone because somebody published a two-character group separator is a worse
/// outcome than one that keeps the format it had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PublishedNumberFormat {
    /// Between the integer and fractional parts, as [`NumberFormat::decimal_separator`].
    pub decimal_separator: String,
    /// Between groups of digits, as [`NumberFormat::group_separator`].
    pub group_separator: String,
    /// Digits per group, as [`NumberFormat::digits_per_group`].
    pub digits_per_group: u8,
    /// The currency symbol, as [`NumberFormat::currency_symbol`]. Absent for a cloud that predates
    /// the field (ADR-0322), and left off the wire while absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency_symbol: Option<String>,
    /// Where the symbol goes, as [`NumberFormat::symbol_position`]. An unknown value is kept.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub symbol_position: Open<SymbolPosition>,
}

impl PublishedNumberFormat {
    /// The domain form, or `None` when the publish does not describe one.
    ///
    /// A separator has to be exactly one character — not zero, which would run the digits together,
    /// and not two, which no formatter here can place. A group of zero digits would loop forever in
    /// any grouping routine that trusted it.
    ///
    /// A symbol that is blank or longer than [`Self::MAX_SYMBOL_CHARS`] is dropped rather than
    /// failing the format: the marks are still good, and the money falls back to its ISO code.
    #[must_use]
    pub fn validate(&self) -> Option<NumberFormat> {
        let mut decimal = self.decimal_separator.chars();
        let mut group = self.group_separator.chars();
        let (decimal_separator, group_separator) = (decimal.next()?, group.next()?);
        if decimal.next().is_some() || group.next().is_some() || self.digits_per_group == 0 {
            return None;
        }
        let currency_symbol = self
            .currency_symbol
            .as_deref()
            .map(str::trim)
            .filter(|symbol| {
                !symbol.is_empty()
                    && symbol.chars().count() <= Self::MAX_SYMBOL_CHARS
                    && !symbol.chars().any(char::is_control)
            })
            .map(str::to_owned);
        Some(NumberFormat {
            decimal_separator,
            group_separator,
            digits_per_group: self.digits_per_group,
            currency_symbol,
            symbol_position: self.symbol_position.clone(),
        })
    }

    /// The longest currency symbol a store accepts, in characters. A symbol is a mark such as `₫`
    /// or `Rs`, not a word; a longer one is dropped and the money falls back to its ISO code.
    pub const MAX_SYMBOL_CHARS: usize = 4;
}

/// The settings on the published `locale` node, as far as the register reads it (ADR-0160).
///
/// The node is older than this type: the cloud's locale publish writes the store's currency,
/// timezone, cutoff, tax posture and cash rounding onto it from the store's country pack, and the
/// edge reads those through [`PublishedLocale`], the node's other view. This type carries only the
/// fields that are settings in [`crate::settings`], which the cloud writes beside them, and leaves
/// the rest to that view. It has no `deny_unknown_fields`, so a node carrying the country's fields
/// parses, and so does one carrying a field from a newer release.
///
/// Every default is what the edge did before the field existed, so a node without a field runs a
/// store as it ran before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct LocaleSettings {
    /// How the store rounds each tax amount and each fee. Read it through
    /// [`LocaleSettings::tax_rounding`], which gives an absent or unknown value its default. Left
    /// off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub tax_rounding: Open<TaxRounding>,
    /// What a combo line's tax is computed on (ADR-0295 decision 1). Read it through
    /// [`LocaleSettings::combo_tax_mode`]. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub combo_tax_mode: Open<ComboTaxMode>,
    /// What voiding one component of a combo does (ADR-0295 decision 9). Read it through
    /// [`LocaleSettings::combo_component_void`]. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub combo_component_void: Open<ComboComponentVoid>,
}

impl LocaleSettings {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "locale";

    /// How the store rounds each tax amount and each fee.
    ///
    /// An absent value, `TAX_ROUNDING_UNSPECIFIED`, and a value this release does not know all read
    /// as [`TaxRounding::HalfUp`], the default and what every store did before the setting existed.
    /// A value from a newer release is never offered to a store that cannot honour it (ADR-0160
    /// decision 5), so the default is what such a store was running anyway.
    #[must_use]
    pub fn tax_rounding(&self) -> TaxRounding {
        match self.tax_rounding.known() {
            TaxRounding::Unspecified | TaxRounding::HalfUp => TaxRounding::HalfUp,
            TaxRounding::Down => TaxRounding::Down,
        }
    }

    /// The store's combo tax mode, before a combo's own override: an absent, unspecified or
    /// unknown value reads as [`ComboTaxMode::AllocateByStandalonePrice`], the default.
    #[must_use]
    pub fn combo_tax_mode(&self) -> ComboTaxMode {
        self.combo_tax_mode.known().effective()
    }

    /// The store's rule for voiding one component, before a combo's own override: an absent,
    /// unspecified or unknown value reads as [`ComboComponentVoid::Refuse`], the default.
    #[must_use]
    pub fn combo_component_void(&self) -> ComboComponentVoid {
        self.combo_component_void.known().effective()
    }
}

#[cfg(test)]
mod tests;
