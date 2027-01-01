# Add a country module

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-10-20

A country module holds everything specific to one country: its tax-invoice rules (`Fiscalization`),
its locale pack (currency, timezone, date/number formats, receipt templates, channel-keyed tax rates),
and any local vendors. The core never changes when you add one, and a fork that serves two of five
countries compiles only those two ([ADR-0027](../adr/0027-country-modules.md)).

Generate it ([ADR-0176](../adr/0176-the-adapter-and-country-standard.md)). Every value the
country's law sets is a required flag, and the command refuses to run without one:

```bash
cargo xtask new country <cc> --display-name <name> --currency <ISO 4217> --exponent <0-4> \
  --prices-include-tax <true|false> --cash-rounding <none|minor units> \
  --tax-rate food=<basis points> --tax-rate alcohol=<bp> --tax-rate exempt=<bp> \
  [--tax-rate food@takeaway=<bp>] --retention-days <n> --language <tag>
```

It writes `countries/<cc>` and does the three edits below for you, in `pos-edge` and `pos-cloud`
alike, and adds the country to no default feature. The module's `Fiscalization` is the shared
offline allocator, so its contract suite passes from the first build. It prints the neighbouring
README lines to paste, which `cargo xtask crates` also shows. Then fill in what it left neutral,
under [Fill in the country's obligations](#fill-in-the-countrys-obligations): the number format, the
tax-code rule, the cash denominations and the invoice number's shape.

## Try it with an illustrative country

Run the generator once on a country that does not exist before you write a real one. Every value
below is **illustrative**: `XA` is an ISO 3166 user-assigned code and `XTS` is the code ISO 4217
reserves for testing, so neither names a real market, and the rates, rounding and retention period
are invented for the example. They are not any country's law. A real country's values come from its
law, confirmed by its owner ([ADR-0105](../adr/0105-a-country-pack-is-values.md)).

<!-- guide:command -->
```bash
cargo xtask new country xa --display-name "Example country" --currency XTS --exponent 2 \
  --prices-include-tax false --cash-rounding 5 --tax-rate food=1000 --tax-rate alcohol=1000 \
  --tax-rate exempt=0 --tax-rate food@takeaway=800 --retention-days 365 --language en
```

Then prove what it wrote: the module passes its own tests and the `Fiscalization` contract suite,
it is wired so `cargo xtask countries` accepts it, and both binaries build with it selected.

<!-- guide:verify -->
```bash
cargo test -p pos-country-xa
cargo xtask countries
cargo check -p pos-edge --no-default-features --features country-xa
cargo check -p pos-cloud --no-default-features --features country-xa
```

The example is not meant to be kept. Remove it with `rm -r countries/xa` and `git checkout --
Cargo.toml Cargo.lock crates/pos-edge crates/pos-cloud`, then run the generator again with your
country's values.
`just guides` runs these steps for you, in a scratch worktree, and fails if any of them stops
working ([How a guide stays true](README.md#how-a-guide-stays-true)).

## Read a real module next

The reference module is [`countries/zz`](../../countries/zz). Three real ones are
written against the same shape and are the better model for a market you actually intend to open:
[`countries/vn`](../../countries/vn), [`countries/jp`](../../countries/jp) and
[`countries/in`](../../countries/in) ([ADR-0105](../adr/0105-a-country-pack-is-values.md)). Read the
one closest to yours: Japan if your tax varies by channel, India if your invoice must print the
rate's components, Vietnam if neither.

## What the three edits are

`cargo xtask new country` makes these. They are listed here for review, and for adding a country
by hand.

`cc` is the lowercase ISO country code (e.g. `vn`, `jp`). The crate **must** be named `pos-country-<cc>`.

1. **The module itself** — `countries/<cc>/` with `Cargo.toml` (`name = "pos-country-<cc>"`), `src/lib.rs`,
   and `tests/`.
2. **The workspace** — add `"countries/<cc>"` to `members` in the root `Cargo.toml`. Without this the
   directory is never compiled, linted, or tested — it *looks* done and isn't.
3. **Each binary that should carry it** — add a `country-<cc>` feature in `crates/pos-edge/Cargo.toml`
   and `crates/pos-cloud/Cargo.toml`, and an arm in each binary's `src/countries.rs`:
   ```toml
   [features]
   default    = ["country-vn", "country-jp", "country-in"]   # pos-edge: every country but the reference one
   country-vn = ["dep:pos-country-vn"]
   [dependencies]
   pos-country-vn = { path = "../../countries/vn", optional = true }
   ```
   A country wired into the workspace but into no binary's features compiles and tests green yet can
   never be selected, and one left out of `pos-edge`'s default is in no released store server
   ([ADR-0390](../adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)) —
   which is why edit 3 exists.

All three edits are checked: `cargo xtask countries` (run by `just links` and `just preflight`) fails
if a `countries/` directory is not a member, is misnamed, is selectable from no binary, or is not in the
store server's default. So a half-finished country fails CI rather than looking finished.

## Fill in the country's obligations

- **Locale pack** — currency, timezone, formats, receipt templates, and the **channel-keyed tax
  rates** (`tax_class` × sales channel; the schema carries this from day one even where v1 uses one
  rate). Types are in `pos-proto`'s locale module.
  The **number format** names the decimal mark, the group mark, the digits per group, and the
  currency symbol with its position (ADR-0322): Vietnam sets `₫` with `SYMBOL_POSITION_AFTER`, so
  `49.000₫`. A pack that chooses no symbol says so with `currency_symbol: None` and
  `SYMBOL_POSITION_UNSPECIFIED`, and its money is written with the ISO code before the amount,
  `JPY 1,000`. Front ends never infer a symbol from a currency code.
  The **date format** names the order of the day, month and year and the character between them, `/`,
  `-` or `.` ([ADR-0370](../adr/0370-a-country-says-how-a-date-is-written.md)): Vietnam's paper reads
  `28/12/2026 19:05`. Leave `invoice_confirmed` false until the country's accountant has confirmed the
  form for a tax invoice; a receipt keeps `2026-12-28` until then.
  Also fill in the three **till** facts ADR-0105 added, because each is wrong by default in some
  market: `prices_include_tax` (Japan and India quote inclusive, Vietnam exclusive),
  `cash_rounding_increment` (India ₹1, Vietnam 1,000 ₫, Japan none), and `cash_denominations` (the
  notes a guest hands over, in minor units — empty means "the exact amount only"). State
  `cash_count_denominations` too: every note and coin in use, ascending, in minor units, which the
  till counts a drawer by ([ADR-0186](../adr/0186-a-drawer-is-counted-by-denomination.md)). Empty
  means no counter, and a store can override it on its locale settings.
  `default_language` is also what a new store's receipts print in
  ([ADR-0160](../adr/0160-everything-a-store-runs-differently-is-published-configuration.md)), where
  [`paper_labels.rs`](../../crates/pos-edge-printing/src/paper_labels.rs) has a table for it.
- **Setting defaults** — `setting_defaults()` lists the settings a new store in the country starts
  with, in its own units: a threshold counted in money, which no single preset in the register can
  get right for every currency ([ADR-0183](../adr/0183-a-country-pack-seeds-a-new-stores-settings.md)). Each key must be in the
  [register](../configuration.md) and each value one its setting takes; a test in `pos-cloud` checks
  every compiled-in pack. Name a value only when an owner has confirmed the figure — the default is
  none, and none is guessed. Vietnam's pack is the example.
- **What the console shows for the country** — `tax_registration_label()` names the seller's tax
  registration as the country's paper prints it ("MST", "登録番号", "GSTIN"), and `civil_timezone()`
  the IANA timezone of a country with one civil time. Both default to none. The console reads them
  on `GET /admin/countries` and offers them on the new-store wizard and the Settings area's Store profile group, and shows a
  store's e-invoice symbol only where `allocate_invoice_symbol` answers
  ([ADR-0269](../adr/0269-the-console-shows-a-countrys-content-from-its-pack.md)), so a new country
  needs no console change for its own content.
- **A starter for a new store** — `starter()` lists tax classes, reason codes and kitchen stations the
  new-store wizard offers ([ADR-0375](../adr/0375-a-new-stores-starter-content-comes-from-its-country-pack.md)).
  Every name has English and may have other languages, and is generic to a restaurant. Give a class
  the same rate constant the rate table uses, on every channel. Leave out a rate the law grants for a
  time and set `has_dated_rate`, so the wizard tells HQ to add it. Empty by default. Each class name
  and rate is to be confirmed by the country's accountant.
- **`Fiscalization`** — if the country has electronic tax invoices, implement the port
  (allocate-range / issue / look-up / reconcile). Its contract suite in `pos-contract-tests` is the
  spec. Invoices key on the **calendar** date, never the business date.

  Most of that port is the same everywhere, so start from
  [`pos_country::offline::OfflineFiscalization`](../../crates/pos-country/src/offline.rs): it holds
  pre-allocated ranges, never-reuse, one-number-per-bill and refusal-on-exhaustion, and takes your
  country's number format. A provider with a real authority **wraps** it — keeping the offline path,
  which is the one that matters when the line drops — rather than replacing it.

## Select it in a build

```bash
cargo run -p pos-edge --no-default-features --features country-vn
```

Nothing has to be selected for an ordinary build: a store server carries every country in its default, and the
country published for each store chooses the one that acts. The line above is for a fork that ships fewer. Deleting
a country you do not ship is deleting nothing — you simply never enable its feature.