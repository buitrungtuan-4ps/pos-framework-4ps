# ADR-0322 — The currency symbol and its position join the published number format, drawn by one integer formatter

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal (v2, in full)
· **Owner** @maintainers-architecture · **Date** 2026-12-25 · Extends
[ADR-0136](0136-a-store-publishes-how-it-writes-numbers.md) · Relates to
[ADR-0028](0028-settlement-and-payment-invariant.md),
[ADR-0105](0105-a-country-pack-is-values.md),
[ADR-0111](0111-a-second-origin-may-address-the-edge.md),
[ADR-0134](0134-a-currency-says-how-many-decimals-it-has.md),
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md)

## Context

ADR-0136 publishes `number_format` (decimal mark, group mark, digits per group) on the `locale`
node, and the till and the receipt draw with it. It does not say **which symbol** a currency is
written with, or **where**. So the till decides in code: `if (m.currency_code === "VND")` appends
`₫`, and every other currency is written `JPY 1,000` (`ui/src/lib/money.ts`). The guest page does
not use the published format at all: it divides `amount_minor` by `10 ** digits` as a float and
formats with `Intl` currency style (`guest/app.js`), which breaks AGENTS.md's no-float rule for
money and can disagree with the till and the paper. Three front ends carry three formatters.

The Vietnamese pack publishes `.` as the group mark (`countries/vn/src/lib.rs`), so a Vietnamese
store's money reads **`49.000₫`**; `49,000₫` is only the compiled fallback for a store that
publishes no format.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep the symbol in each front end's code | Nothing to change | A branch per currency in three places; the guest page's float stays |
| B. A new money-format model replacing ADR-0136's | One shape for everything | Replaces a published, working record for two missing facts |
| C. **Two optional fields on ADR-0136's `number_format`, defaulted by the pack, and one shared integer formatter** | Additive; the country pack stays the one place a country's facts live | One `pos-proto` change and every pack sets two values |

**C.**

## Decision

1. **Two optional fields on `number_format`:** `currency_symbol` (a short string, such as `₫`) and
   `symbol_position`, an enum `SYMBOL_POSITION_UNSPECIFIED`, `_BEFORE`, `_BEFORE_SPACED`, `_AFTER`,
   `_AFTER_SPACED`, read as `Open<E>` so an unknown value is kept. They join `NumberFormat` on the
   pack (`pos_proto::locale`) and `PublishedNumberFormat` on the published node, each
   `#[serde(default)]` and left off the wire when absent.
2. **The country pack sets them** (ADR-0105). Vietnam: `₫`, `SYMBOL_POSITION_AFTER`, so `49.000₫`,
   what a Vietnamese till already shows. A pack that sets neither (today Japan, India and the
   reference pack, until their owners choose) keeps the ISO code before the amount with a space,
   which is what the till draws for them now. A symbol is never inferred from a currency code in
   front-end code.
3. **Fallback.** Absent on the wire (an older cloud), or unspecified, means the ISO code before the
   amount with a space, marked in code as the never-blank fallback (ADR-0320 decision 4, class 6).
   The cloud releases before the edges' rings, so a store normally reads the fields as soon as its
   till can use them; in any window where it cannot, a Vietnamese till reads `VND 49.000`: the
   amount is still exact and unambiguous.
4. **One formatter.** `packages/shared/format/money.js`, a plain ES module with JSDoc types, takes an
   integer `amount_minor`, the exponent (ADR-0134) and a number format, and returns the string using
   **integer arithmetic only**: no float, no `Intl` currency style. The till, the console and the
   guest page import it; the `if (VND)` branch and the guest page's division go. The console keeps
   ADR-0136's split (amendment 1): where it draws with the reader's marks it passes the reader's
   separators to the same formatter. How the guest page receives the store's format with its menu
   is the guest page's record.
5. **Shared test vectors.** One vector file in `packages/shared/format/` (amount, exponent, format,
   expected string; negative amounts, zero, exponent 0 and 2, each position, each pack) is read by the
   JS formatter's tests and by a Rust test against the receipt's formatter
   (`crates/pos-edge-printing`) for the digits, marks and grouping they share. Whether the paper
   prints the symbol is not changed here: the receipt is a legal document (ADR-0136) and a change to
   it is its own decision.
6. **`PROTOCOL_VERSION` does not move.** This is an additive `pos-proto` change: two optional
   fields on types that carry no `deny_unknown_fields`, the rule of `docs/naming-and-api.md` §11 and
   the shape `currency_exponent` and `number_format` themselves took. An older edge ignores the
   fields; a newer edge under an older cloud reads them absent and falls back (decision 3). The
   edge's `/api` answer that carries `number_format` gains the two fields optionally (ADR-0111), so a
   newer till under an older edge falls back the same way.

## Consequences accepted

- Every country pack's `NumberFormat` literal names the two values; a pack that has no symbol says
  so explicitly.
- `docs/openapi-edge.json` (where `NumberFormat` appears) and the generated till types grow,
  through their generators (`pnpm gen:api`); the `pos-proto` snapshots
  are updated with `POS_UPDATE_SNAPSHOTS=1` in the implementing PR. No event, permission, route or
  setting changes.
- The guest page's prices change from `Intl`'s currency style to the store's published format; that
  is user-visible and carries a `changes/` file in the PR that does it.
- Japan, India and the reference pack see nothing until their packs set a symbol, each by its own PR.
- `digits_per_group` stays a single number; India's lakh grouping is still ADR-0105's separate change.
