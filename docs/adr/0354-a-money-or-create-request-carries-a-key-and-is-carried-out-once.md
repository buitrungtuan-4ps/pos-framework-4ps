# ADR-0354 — A money or create request carries a key, and is carried out once

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0204](0204-a-money-act-with-no-answer-is-never-rolled-back-blind.md) decisions 4 and 5 · Extends
[ADR-0346](0346-a-store-runs-one-command-at-a-time-and-finishes-what-it-starts.md) · Relates to
[ADR-0064](0064-edge-order-in.md), [ADR-0111](0111-a-second-origin-may-address-the-edge.md), [ADR-0173](0173-the-till-declares-each-piece-of-store-data-once.md)

## Context

`naming-and-api.md` promises an `idempotency-key` header and no edge route reads one. A till whose request
gets no answer may not send it again, so it reads the bill until the edge shows what happened, and an act
with nothing to read stays unconfirmed. ADR-0346 makes a started command finish, so a second copy of the
same request is now the one thing that can still pay twice.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep re-reading, never re-send | The till never gets the act's own answer, and some acts have nothing to read |
| B | Keys in memory | Lost at a restart, which is when they are needed |
| C | **The key in the act's own transaction, the answer kept beside it** | One table, one port |

**C.**

## Decision

1. **The header.** `idempotency-key`, 16 to 64 characters of `A–Z a–z 0–9 _ -`, minted by the device once
   for each act a person starts.
2. **Required** on the route of every catalogue act whose effect is `ACTION_EFFECT_MONEY`, and on the
   creates: an order, a line (typed, scanned or weighed), a bill, a custom record and a gateway call. A
   test holds that list against the action catalogue. Missing there: `400 IDEMPOTENCY_KEY_REQUIRED`,
   nothing read. **Honoured when sent** on every other `/api/*` route that is not a read. Not read on
   pairing, activation, sign-in or the print agent.
3. **The key is written in the act's own transaction.** A new port, `RequestLedger`, shaped as
   `IntakeLedger` is, puts one row in the transaction of the request's first commit: key, a fingerprint
   of method, path and body, device, employee and time. The one commit helper writes it, so no command
   changes. A plain insert: a second row for one key fails its commit, and the act with it.
4. **The fingerprint is a keyed hash** under a secret the edge keeps in its vault. A body can carry an
   approver's PIN, which the store otherwise holds only as Argon2, so a bare hash would weaken it.
5. **The answer is kept when the handler ends**, in the request's own task, which finishes although the
   device left: status, `pos-error-reason` and body, at most 32 KiB. It cannot be in the transaction,
   because it tells of the receipt and the drawer, which nothing waits for under the turn. A route whose
   answer may carry a personal value keeps status and reason only.
6. **A request with a known key runs nothing.** It takes no turn, prints nothing and opens no drawer.
   - Same fingerprint, device and person: the kept answer, with `idempotency-replayed: true`.
   - The first is still running: `409 REQUEST_IN_PROGRESS`. Running keys are held in memory, one per
     running request, entered before the ledger is read.
   - Committed, no answer kept (the store stopped in between): `409 REQUEST_DONE_ANSWER_NOT_KEPT`. The
     till reads the subject, as ADR-0204 has it.
   - Another body or route, another device or another person: `422 IDEMPOTENCY_KEY_REUSED`. The first
     answer is not shown.
7. **A refusal that wrote nothing leaves the key free.** That covers `STORE_BUSY`, a failed check and a
   malformed body. The same request with the same key is decided afresh. A refusal after a commit, such
   as a card recorded and then no terminal, is an answer and is kept.
8. **Kept for 24 hours**, then swept hourly in bounded batches. Never sent to the cloud.
9. **The till sends again, with the same key.** With no answer (no response, a `408`, or a `5xx`) it
   sends the same request and key on ADR-0204's schedule: every 2 s for 30 s, then every 10 s. What
   comes back is the act's own answer. ADR-0204 decision 4 becomes "never a second key": while an
   answer is unknown the till mints no new key for that act on that subject, and the unconfirmed mark
   stays. Decision 5's unconfirmed act is answered the same way wherever the act writes an event.

## Configuration

None. The 24 hours and the 32 KiB are constants: no store has a reason to differ.

## Consequences accepted

- An older till or second origin that sends no key is refused on the required routes. The key is made
  required before launch for that reason: first the edge honours it, then the till sends it, then the
  edge requires it.
- An act that writes no event has no transaction to hold its key and runs again when sent again.
- Two writes for each keyed act, and one day of answers on the store's disk. The size is to be measured.
- The cloud's own routes are not changed by this record.
