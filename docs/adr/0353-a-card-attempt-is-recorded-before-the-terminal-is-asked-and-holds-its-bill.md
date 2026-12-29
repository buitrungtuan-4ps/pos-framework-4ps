# ADR-0353 — A card attempt is recorded before the terminal is asked, and holds its bill

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0230](0230-a-card-is-taken-through-the-terminal-port-and-an-unknown-result-parks-the-bill.md) decisions 2, 3 and 5 and
[ADR-0346](0346-a-store-runs-one-command-at-a-time-and-finishes-what-it-starts.md) decision 2 · Relates to
[ADR-0243](0243-a-hand-confirmed-card-needs-a-manager.md), [ADR-0354](0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md), [ADR-0356](0356-what-the-store-has-answered-is-on-its-disk.md)

## Context

`take_card_at` checks the bill, mints the payment id, asks the terminal, and only then writes. Until the
answer is written the log knows nothing of the attempt. A store server that stops in between leaves a card
that may be charged and a bill that looks unpaid. Two tills can both pass the checks and both ask a
terminal. A decline writes nothing. A parked bill refuses a payment, a settle and a void, but not a split,
a merge, a discount, a comp or a fee waive, and a capture that no longer fits the bill can then never be
recorded. The port looks an attempt up by the terminal's reference, which the store does not hold if it
stopped before the answer.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the order, add a lock per bill | A stop mid-ask still leaves nothing in the log |
| B | A new event type for the request | A store rolled back below this release ignores it and takes a second payment |
| C | **The same event, written first, with a new outcome** | One more outcome token for readers to know |

**C.**

## Decision

1. **One additive token, no new event or field.** `PAYMENT_OUTCOME_REQUESTED`: the terminal is about to
   be asked. The attempt is a `billing.payment.captured` with that outcome, `method` card, the amounts
   and `split_ways` as asked, and no `terminal_reference`. A reader that does not know the token reads it
   as unspecified: the cloud counts only `CAPTURED`, and an older edge parks the bill.
2. **The attempt is recorded in one turn before the terminal is asked.** That turn checks the bill, the
   amount, the permission and every refusal a payment would meet, mints the `payment_id`, commits and
   folds. The terminal is asked with no turn held. Its answer is recorded in a second turn that always
   waits. Every later event carries the same `payment_id`.
3. **A bill with an open attempt is held.** It stays `OPEN`. The hold is the attempt whose last outcome
   is neither `CAPTURED` nor `DECLINED`, at most one per bill, rebuilt from the log. While it lasts,
   every other act on the bill or its lines is refused: any tender, a second card, settle, void, split,
   merge, discount, comp, fee waive and a line's void. The reason is `CARD_IN_PROGRESS` while this
   process is still asking, and `CARD_RESULT_UNKNOWN` otherwise. Reads, a check print and the resolve
   route stay open. Two tills asking for one bill: the second waits for the turn, finds the hold, and is
   refused before any terminal is asked.
4. **Every answer is written.**
   - Captured for the amount asked: `CAPTURED` with the reference, settling the bill when it covers it.
   - Declined, or the terminal was never reached: `DECLINED`, and the hold ends. `DECLINED` means no
     money moved. The till still hears `CARD_DECLINED` or `CARD_TERMINAL_UNAVAILABLE`.
   - Unknown, another amount, a token not recognised, or no answer within
     `billing.card_answer_wait_seconds`: `UNKNOWN`, with the reference when there is one. The hold stays.
5. **A store that stops midway needs no recovery code.** On start the fold finds the attempt still
   `REQUESTED`, so the bill is held and shows as unknown. Nothing is written at start and the terminal
   is never asked again by the edge on its own: a second `authorize` could prompt a guest's card with
   no cashier present. A person resolves it.
6. **The port finds an attempt by the store's own id.** `look_up` and `void` take the `payment_id` and
   the reference when the store holds one. An adapter passes the `payment_id` to the terminal as its
   merchant reference. `NOT_FOUND` is allowed only where the terminal can search by that id and has
   nothing; an adapter that cannot search answers `UNKNOWN`. A change to `pos-ports`, made now because
   only the fake implements it.
7. **Cancel never ends the hold on the store's word alone.** Cancel asks the terminal to void. `DECLINED`
   is written only when the terminal confirms. `CARD_ALREADY_CAPTURED` and an unreachable terminal leave
   the hold. Confirm from the slip stays as ADR-0243 has it.
8. **A capture reported after the attempt was closed is recorded, never dropped and never forced.** It is
   written `UNKNOWN` again under its `payment_id`, which holds the bill if it is still open, and the
   terminal is asked once to void it. A person confirms it onto the bill if the bill still owes it, or
   voids it on the terminal.
9. **The request need not outlive the wait.** The route keeps its shape. The request limit answers `408`
   while the command runs on (ADR-0346 decision 5). `GET /api/bills/{id}/card` gains `outcome`, and the
   till reads it until the attempt closes. A `408` is no answer, not a refusal.
10. **A card by hand where a terminal exists** follows `billing.card_by_hand`. The counter screen takes
    its card through the terminal as the table screen does.

## Configuration

- `billing.card_answer_wait_seconds`: 30 to 300, **default 120**. To be confirmed with the terminal vendor.
- `billing.card_by_hand`, read only where the edge has a terminal: `CARD_BY_HAND_MANAGER` (**default**,
  approved and recorded as ADR-0243's confirm is), `CARD_BY_HAND_ALLOWED`, `CARD_BY_HAND_REFUSED`.
- Fixed: the record before the ask, the hold, no guessed outcome.

## Consequences accepted

- A declined card and an unreachable terminal now leave two events each.
- Shift close is not refused by a held bill. The attempt stays on the bill and on the cloud's list.
- A capture whose bill is no longer open can only be voided on the terminal. A refund is not built.
- The cloud's unresolved list is the attempts whose last outcome is neither `CAPTURED` nor `DECLINED`.
- Nothing here is proved on a real terminal. Whether a vendor's terminal can be searched by the
  store's id is the first question for the first adapter.
