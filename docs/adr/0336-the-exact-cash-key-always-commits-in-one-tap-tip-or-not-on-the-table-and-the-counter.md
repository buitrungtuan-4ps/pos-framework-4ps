# ADR-0336 — The exact-cash key always commits in one tap, tip or not, on the table and the counter

**Status** Accepted 2026-12-27 under the owner's decision of 2026-12-27 · **Owner**
@maintainers-architecture · **Date** 2026-12-27 · Extends
[ADR-0321](0321-the-tills-frame-is-bounded-and-what-the-operator-sees-follows-the-device-class.md)
decision 8 · Relates to [ADR-0028](0028-settlement-and-payment-invariant.md),
[ADR-0109](0109-counting-the-taps-an-operator-makes.md),
[ADR-0196](0196-every-act-paints-first-and-money-waits-for-the-edge.md),
[ADR-0204](0204-a-money-act-with-no-answer-is-never-rolled-back-blind.md)

## Context

- ADR-0321 decision 8 made the table pay screen's **Exact** key commit the cash tender in one tap.
  It was built only for a bill with no tip: `CashKeys` draws the committing key while the amount owed
  is the sale alone (`ui/src/screens/Pay.tsx`, `payExact`). Once a tip is added, the first key reads
  the sale plus the tip and only **chooses** it, like a note, and Take cash then commits. *Settle a
  dine-in table in cash, taking a tip* costs **4** taps (`ui/scripts/step-tasks.mjs`), above the
  three a rare act may take.
- The counter (`ui/src/screens/Takeaway.tsx`) never got decision 8. Its **Exact** key is always a
  choice that Take cash takes: a plain cash charge is **3** taps, with a tip **4**.
- So the same key, with the same label and the amount it takes printed under it, commits on one
  screen, selects on the other, and on the first one changes behaviour when a tip is added. That is a
  mode error: the operator cannot tell from the key which one they will get.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **The exact key always commits the amount it shows, tip or not, table and counter** | A mis-tapped tip settles with the wrong tip, one tap later |
| B | Keep today's: commit without a tip, select with one; select on the counter | The mode error above; 4 taps for a tipped settle |
| C | A store setting choosing commit or select | A flag for a behaviour nobody asked to vary (`docs/design-principles.md`); two behaviours to test and train |

**A.**

## Decision

1. **The exact key commits.** On the table pay screen and on the counter, the key for exactly what
   is owed, the sale plus whatever tip is chosen, records the cash tender for that amount in one tap.
   It is drawn as **Exact** with the amount under it, so its label always says what it takes. The
   other notes and Other amount still choose, and Take cash still commits them.
2. **The counter gets decision 8 as well.** Its Exact key behaves as the table's does.
3. **The tip stays its own tap, before the exact key.** The key's amount follows the tip as soon as
   the tip key is tapped, and the key waits, like every cash key, until the edge's figure is in.
4. **No flag, no setting.**
5. **Each screen's change is its own pull request** with its own step-budget change in
   `ui/scripts/step-tasks.mjs`: the table's tipped settle 4 → 3; the counter's cash charge 3 → 2 and
   its tipped charge 4 → 3. ADR-0321 decision 9's three-tap ceiling for a money path holds. Each
   pull request updates `docs/ui-ux.md` and the replays that read the old taps.

## Consequences accepted

- **A mis-tap costs more.** A wrong tip key followed by Exact settles with that tip; before, Take
  cash was one more look. It is bounded as decision 8 says: the money act waits for the edge
  (ADR-0196, ADR-0204), the tip is its own ledger line (ADR-0028), and a settled bill is voided only
  with approval.
- **UX:** one rule for one key on both screens; one tap fewer for every tipped cash settle and every
  counter cash charge. A guest handing over a note still costs the note key then Take cash.
- **Multi-country, nothing hardcoded:** the amount is integer minor units in the bill's currency,
  shown by the shared formatter; the label is a translation key; the tip percentages and cash
  rounding stay the store's published configuration. No country or currency branch.
- **Performance:** fewer taps, no new code path; the key calls the act the screen already has.
- No `pos-proto`, event, permission, route, setting or package-property change.
