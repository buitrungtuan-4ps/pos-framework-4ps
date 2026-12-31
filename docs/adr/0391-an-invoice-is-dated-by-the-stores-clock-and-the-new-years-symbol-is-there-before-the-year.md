# ADR-0391 — An invoice is dated by the store's own clock, and the new year's symbol reaches the store before the year does

**Status** Accepted 2026-12-31 (design review, delegated by the owner; the accountant's questions stay open, with the
defaults named) · **Owner**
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
   E-invoices screen, and an alert is raised for any store without a next symbol from 15 December. The tenant's next
   correction symbol is allocated ahead in the same way. Both new fields join those a rollback keeps
   ([ADR-0344](0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md), Amendment 1):
   an earlier version must never bring back a symbol, or take one away.
4. **The store chooses the published symbol whose year is the invoice's year**, by its country's rule. The old one
   stays valid for its year and is never used after it, even while it is still published. After the new year the
   job moves the next symbol into its place; that changes nothing a store does.
5. **A store that holds no symbol for the date sells, and the invoice waits.** The bill settles, and its invoice joins
   the queue ADR-0229 already keeps, marked as waiting for a symbol. It is issued, numbered and dated when one
   arrives. The till says so, and the cloud alerts. The queue's bound stands: past it, the sale is refused as today
   with `E_INVOICE_SYMBOL_MISSING`. A store that never had a symbol is refused at once, also as today, because that
   is a store not yet set up.
   - An invoice still waiting when its country's latest moment passes raises a Critical alert naming the store and the
     bills. Whether the store may go on selling then is the accountant's; until answered, it sells.
   - The cloud follows each invoice that was scheduled or is waiting until its `issued` event arrives, and the alert
     stands until then.
6. **Numbers are never reused.** Each symbol has its own sequence from 1, kept by symbol in the store's log. The
   ledger never gives a symbol twice, and a replacement box is given new symbols for both years.
7. **A clock set back never dates an invoice before the one it follows, and never by guessing.** The order that
   matters is each symbol's own, so the rule is kept per symbol: the store compares its clock with the last invoice
   it issued under the symbol it is about to use.
   - *Up to ten minutes earlier*, which is what a time server's correction does: the invoice takes the last one's
     instant.
   - *More than that*: one of the two clocks was wrong, and the store cannot tell which. The invoice waits, as in
     decision 5, with an alert. It is issued when the clock has passed the last invoice, or once the right time is
     confirmed: by the store's own measurement against its time server, or by an operator on the E-invoices screen.
     It then takes the confirmed date, even where that is before the misdated invoice.
   - *A clock known to be wrong issues nothing.* While that measurement, not older than an hour, says the clock is off
     by more than ten minutes, invoices wait. Most misdated invoices are stopped here, before there is one to follow.

   The review proposed one order for the whole store, and never going back to an earlier year's symbol. Kept per
   symbol instead, a clock that jumped into January for one invoice in December does not lock the store out of its
   December symbol for the rest of the month: that symbol's own numbers and dates are still in order.
8. **A replaced box does not issue what the old one left waiting until a person says so.** The queue lives in the
   store's log. A box restored from the disk or an archive brings it back; an empty one starts without it. The cloud
   knows every invoice it saw scheduled and not issued (decision 5), and lists them on the E-invoices screen after
   the lease is bumped. It cannot know whether the old box issued one offline before it died, and a bill must not
   have two invoices. So an operator releases them, having said the old machine is off or wiped; the new box then
   issues them under its own symbol. Bills the old box never sent are lost with it, as every other event is
   ([ADR-0123](0123-a-superseded-box-opens-nothing-new.md)).
9. **A country whose symbols name no year has one symbol, valid on every date.** The country module answers which year
   a symbol names, or none. The store server itself knows no format.

## The nights that matter

| Case | What happens |
|---|---|
| Offline from 20 December to 3 January | Holds both symbols; changes at 00:00 local by itself |
| Offline since November | Sells; the invoices of the new year wait for its symbol, then issue in order |
| Bill opened on 31 December, paid at 00:10 | Dated 1 January, new symbol |
| Paid on 31 December, invoice scheduled for after midnight | Issued on 1 January: that date, new symbol. See the question |
| Correction in January of a December invoice | Dated in January under this year's correction symbol; it names the invoice it corrects |
| Clock a day ahead, time server reachable | Known within minutes: invoices wait until it is right |
| Clock ran a month ahead for one invoice, then set right | Invoices under that symbol wait until the measurement confirms the time, then take the right date |
| Box replaced on 1 January with invoices waiting | Listed at HQ, issued by the new box once released |

## Consequences accepted

- Two optional fields on a published node, in `pos-proto`: the owner's review. A new flag on
  `fiscal.invoice.scheduled` is not needed; an invoice waiting for a symbol is due at once and has none.
- The order of building: first the zone in the cloud (decisions 1 and 2), which a store needs in January, then the rest.
- A tenant uses up to twice as many of its 676 yearly indexes in December only if it opens stores; otherwise the
  next year's are a new series.
- A new daily job, on the lease the other jobs use.

## Questions for the accountant, and what holds until they are answered

| Question | Until answered |
|---|---|
| A sale paid on 31 December whose invoice is created after midnight: the date and symbol of the sale, or of the creation? | Of the creation, as ADR-0229 does today |
| May a store without a valid symbol take the payment and issue the invoice later, or must it refuse the sale? And once the latest moment has passed? | It takes the payment and issues later, with the alert; it goes on selling |
| May next year's symbol be registered and given out in December? | From 1 December |
| What corrects an invoice misdated by a wrong clock? | Nothing automatic. HQ sees it and corrects it by hand |

Each answer is one place in the code. That a correction is dated in the zone of the store it corrects is decided here,
not asked.

## How it is proved

Tests at 23:59:59.999 and 00:00:00.000 local for Vietnam, Japan and India on 31 December, for an ordinary, a scheduled
and an offline invoice; a correction approved at 00:30 local in the middle of the year; a store with only the old
symbol, which sells, queues and later issues in order without a gap; a clock set back by nine minutes, by eleven, and by a
month, with and without a time server; a replaced box in December, whose symbols no other box has held, and one that
issues nothing the old box left waiting until it is released.
