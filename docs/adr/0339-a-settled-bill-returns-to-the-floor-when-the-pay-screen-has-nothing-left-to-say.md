# ADR-0339 — A settled bill returns to the floor when the pay screen has nothing left to say

**Status** Proposed 2026-12-27; waits on the owner's decision between options A and B below ·
**Owner** @maintainers-architecture · **Date** 2026-12-27 · Supersedes in part
[ADR-0321](0321-the-tills-frame-is-bounded-and-what-the-operator-sees-follows-the-device-class.md)
decision 8 (the return to the floor after **every** settle) · Relates to
[ADR-0109](0109-counting-the-taps-an-operator-makes.md),
[ADR-0128](0128-a-bill-splits-and-merges.md),
[ADR-0164](0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md),
[ADR-0165](0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md),
[ADR-0336](0336-the-exact-cash-key-always-commits-in-one-tap-tip-or-not-on-the-table-and-the-counter.md)

## Context

- ADR-0321 decision 8 says that after a bill settles the till returns to the floor with a toast
  «Đã thanh toán · In lại». Its first half (exact cash in one tap) is built; the return is not.
- The settled panel (`ui/src/components/PaySettled.tsx`) is more than "Paid". It carries the
  **change to hand back**, as the largest figure on screen; **Pay the next bill** on a split table
  (ADR-0128); a receipt that **did not print**; a drawer that **did not open** (ADR-0165); and a
  receipt number the till could not read after a lost answer.
- A toast leaves on a timer. The change is a sum of money the cashier counts out with their eyes on
  the drawer, for longer than a toast stays, and no other screen shows it again. A split table sent
  to the floor costs two taps to reach its next part, where it costs one today.
- The eight-tap task of decision 9 pays **exact** cash, which never has change.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **Return to the floor only when the pay screen has nothing left to say; otherwise the settled panel stays, as today** | Two endings to a settle; a note-and-change settle keeps its Back to floor tap |
| B | Always return; the toast carries the change at the largest type and stays until dismissed | A money figure in a floating strip over the room that any tap on the shared till can leave behind; it still costs a tap to dismiss; the failures and the next bill need a place in it too, so the toast becomes the panel |
| C | Always return; the change on a longer timer | A figure the cashier is still counting from disappears by itself |
| D | Return after a pause on the panel | The screen moves under the cashier's hand without a tap; a tap aimed at Print again lands on a table |

**A.**

## Decision

1. **A settle with nothing left to say returns to the floor at once**, with the toast. That is: no
   change to hand back, no other bill open on the table, no receipt that should have printed and
   did not (it printed, went to its printer's queue, or the store asks for none or has no printer
   set up, which is its ordinary state), the drawer did not fail to open, and the receipt number was
   read. Exact cash, a card and a QR transfer on an unsplit table are this case.
2. **Anything else keeps the settled panel**, unchanged, until the cashier leaves it: the change as
   the largest figure, Pay the next bill, the failure in its own words, Print again, Back to floor.
   ADR-0321 decision 8's "after a bill settles the till returns to the floor" is superseded for
   these cases only.
3. **The toast** is on the floor only, so it never covers another screen's money acts. It says
   *Paid* and offers **Print again** to a person with `billing.receipt.reprint`: ADR-0164's marked
   copy, counted, in one tap, and the toast then says what came of the copy. It stays **10 seconds**,
   is held while it has focus or the pointer and while a copy is out, and has its own dismiss. A new
   settle replaces it: one toast, never a queue. It is a polite live region. After it, the bill is on
   Today's recent bills, as before.
4. **The counter is unchanged.** It has no floor; its settled block already ends in *Next order*.
5. **No flag, no setting.** The rule reads the settle's own answer.
6. **Step budget** (`ui/scripts/step-tasks.mjs`): decision 9's task is declared at **8**; the table
   settles that now end on the floor say so in their outcome. No budget rises.

## Consequences accepted

- **UX:** the cashier is back on the floor with no tap whenever nothing is owed to the guest or the
  table, and the money they must count out never moves or times out. The cost is two endings; the
  rule is one a cashier can say: *the till waits when it has something to tell you*.
- **Multi-country, nothing hardcoded:** the rule reads the settle's answer (minor units, the print
  and drawer outcomes), not a country, currency or tender list; a market that pays mostly in notes
  keeps the change panel, one that pays by card or QR mostly sees the floor. The toast's words are
  existing translation keys in every catalogue.
- **Performance:** one small component on the floor and one timer while a toast shows; no new
  request, dependency or route. The till's entry ceiling does not move.
- No `pos-proto`, event, permission, route, setting or package-property change.
