# ADR-0391 — An invoice is dated by the store's own clock, and the new year's symbol reaches the store before the year does

**Status** Proposed (design review; the question to the accountant below stays open) · **Owner**
@maintainers-architecture · **Date** 2026-12-31 · Amends
[ADR-0240](0240-the-cloud-allocates-each-issuing-points-invoice-symbol.md) (the year of a symbol, and "a scheduled
roll-over is left for later") · Needs
[ADR-0390](0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md) (the store reads its
country's rule) · Relates to [ADR-0225](0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md),
[ADR-0229](0229-the-e-invoice-issue-moment-is-a-schedule.md),
[ADR-0241](0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md),
[ADR-0245](0245-an-invoiced-bill-is-corrected-by-the-route-the-store-chooses.md)

## Context

A Vietnamese symbol carries its year: `1C26MAA` numbers 2026 only. Three things are wrong around it.

- **The cloud takes the year from UTC.** Vietnam is seven hours ahead, so from 00:00 to 07:00 on 1 January a store
  is given last year's symbol.
- **A correction is dated in UTC, all year.** The cloud dates a correction invoice itself. One approved before 07:00
  in Vietnam carries the day before.
- **Nobody notices.** The store dates each invoice by its own zone, correctly, and numbers it under whatever symbol
  is published. The country's rule that an invoice may not cross its symbol's year exists in `countries/vn`, and
  nothing in the store server calls it. ADR-0240 says the store refuses with `WrongYear`; it does not.

A store that did refuse would stop selling at midnight on the busiest night of the year until somebody in the
office allocated a symbol. So the symbol must already be there.

Every other date was looked at. What the store puts on paper or in an event already uses its own zone. In the cloud,
the overdue-invoice alert counts its deadline in UTC, seven hours late for Vietnam. Dates of the archive, the access
review and the email header are the operator's records and stay in UTC.

## Options considered

| | For | Against |
|---|---|---|
| A. Fix the zone only; allocate on 1 January | Smallest | A store offline over the night has no valid symbol, and every store waits for the cloud at 00:00 |
| B. The store derives its new symbol from the old one | Needs no cloud | The store would write a legal identity the ledger does not hold; two boxes of one store could derive the same one |
| **C. The cloud allocates the next year's symbol ahead, and the store chooses by the invoice's date** | Nothing has to happen at midnight; the ledger still gives every symbol; the store works offline | A store that has been offline since before the cloud sent it still has none (decision 5) |

**C.**

## Decision

1. **One date per invoice, from the store's zone.** The instant the invoice is issued, in the store's published
   timezone, gives its date; that date gives the year; the year gives the symbol. All three come from one reading of
   the clock, so a sale at 23:59:59.9 cannot be dated in one year and numbered in the other. The cutoff hour that
   closes a trading day plays no part.
2. **The cloud uses the same rule**: for the year of every symbol it allocates, and for the date and symbol of a
   correction, which take the zone of the store whose invoice is corrected. The overdue alert counts its deadline in
   that zone. A store with no timezone published is given no symbol, with a reason, and never a UTC one.
3. **The next symbol is published ahead.** The `einvoice` node gains `next_symbol` and `next_offline_symbol`. From
   1 December, local, a cloud job gives each store whose allocation is automatic its next year's symbols, from the
   same ledger, and publishes them. The job runs daily, so a store that failed or was opened in December is given
   its own the next day, and one opened then is given both at once. A store that allocates by hand is listed on the
   E-invoices screen, and an alert is raised for any store without a next symbol from 15 December.
4. **The store chooses the published symbol whose year is the invoice's year**, by its country's rule. The old one
   stays valid for its year and is never used after it, even while it is still published. After the new year the
   job moves the next symbol into its place; that changes nothing a store does.
5. **A store that holds no symbol for the date sells, and the invoice waits.** The bill settles, and its invoice joins
   the queue ADR-0229 already keeps, marked as waiting for a symbol. It is issued, numbered and dated when one
   arrives. The till says so, and the cloud alerts. The queue's bound stands: past it, the sale is refused as today
   with `E_INVOICE_SYMBOL_MISSING`. A store that never had a symbol is refused at once, also as today, because that
   is a store not yet set up.
6. **Numbers are never reused.** Each symbol has its own sequence from 1, kept by symbol in the store's log. The
   ledger never gives a symbol twice, and a replacement box is given new symbols for both years.
7. **A country whose symbols name no year has one symbol, valid on every date.** The country module answers which year
   a symbol names, or none. The store server itself knows no format.

## The nights that matter

| Case | What happens |
|---|---|
| Offline from 20 December to 3 January | Holds both symbols; changes at 00:00 local by itself |
| Offline since November | Sells; the invoices of the new year wait for its symbol, then issue in order |
| Bill opened on 31 December, paid at 00:10 | Dated 1 January, new symbol |
| Paid on 31 December, invoice scheduled for after midnight | Issued on 1 January: that date, new symbol. See the question |
| Correction in January of a December invoice | Dated in January under this year's correction symbol; it names the invoice it corrects |
| Store clock wrong by a day | Dates are wrong, as today; the Devices screen already shows the drift |

## Consequences accepted

- Two optional fields on a published node, in `pos-proto`: the owner's review. A new flag on
  `fiscal.invoice.scheduled` is not needed; an invoice waiting for a symbol is due at once and has none.
- A tenant uses up to twice as many of its 676 yearly indexes in December only if it opens stores; otherwise the
  next year's are a new series.
- A new daily job, on the lease the other jobs use.

## Question for the accountant

*An invoice for a sale paid on 31 December may be created after midnight, because it was scheduled for the night or
because the store had no symbol for the new year. Must it carry the date and symbol of the sale (31 December, the
old year) or of its creation (1 January, the new year)? And may a store take the payment first and issue the invoice
hours later when it has no symbol, or must it refuse the sale?*

This record takes the date of creation, as ADR-0229 does today, and takes the payment. Both answers are one place in
the code. That a symbol may be registered and allocated in December for the next year is also to be confirmed.

## How it is proved

Tests at 23:59:59.999 and 00:00:00.000 local for Vietnam, Japan and India on 31 December, for an ordinary, a scheduled
and an offline invoice; a correction approved at 00:30 local in the middle of the year; a store with only the old
symbol, which sells, queues and later issues in order without a gap; a replaced box in December, whose symbols no
other box has held.
