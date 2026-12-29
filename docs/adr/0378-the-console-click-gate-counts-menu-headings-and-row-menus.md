# ADR-0378 — The console's click gate counts menu headings and row menus

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner**
@maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0109](0109-counting-the-taps-an-operator-makes.md) · Supersedes the number, not the rule, in
[ADR-0338](0338-making-one-setting-live-takes-five-clicks-the-fifth-is-the-review.md) decision 2 and
[ADR-0342](0342-turning-a-capability-off-takes-five-clicks-from-the-features-group.md) decisions 1 and 2

## Context

- The console's step gate declares each core flow's clicks (`dashboard/scripts/step-tasks.mjs`) and a
  browser replays them. Its browser half opens a closed menu group, the **Kỹ thuật** heading and a
  row's action menu without counting them, and says so in its own comments.
- A person clicks them. Counted in the browser on 2026-12-29, from the store overview with the menu
  as a first visit finds it, 17 of the 19 flows cost one or two clicks more than declared.
- ADR-0338 and ADR-0342 fix their flows at 5, which "may fall, never rise", so a new number for them
  needs a record even though no screen changes.
- Routine flows have no ceiling: correcting an e-invoice, approving a correction, adding a person and
  giving them a role, applying everything pending, archiving a role.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Leave the headings uncounted | The gate states a cost nobody pays, and moving a screen under a heading costs nothing in it |
| B | **Count every heading and row menu a flow must open, and restate the ceilings once** | The numbers rise, on paper only |
| C | Keep every menu group open | Removes the clicks for real, and undoes the short menu; its own decision |

**B.**

## Decision

1. **A click on a menu heading or on a row's action menu is a step**, declared like any other. The
   replay clicks only what is declared, and fails when a heading hides the next step.
2. **A flow starts on the store overview with the menu as a first visit finds it.** A remembered open
   group makes a real visit cheaper, never dearer.
3. **A picker stays one step.** A picker sets the value of a field already on the screen. Opening it
   and choosing are one step, as typing a value is. A menu that leads to a command or to another
   screen is not a picker, and each click on it counts.
4. **The ceilings are restated once, to the count below.** The difference is only what was not
   counted. No screen changes. For a person whose menu group is already open, each flow costs what
   was declared before. After that each may fall, never rise.
5. **The five flows named above are declared**, each with the count the browser measures as its first
   ceiling. The pull request that declares them states each count beside its ceiling for that kind of
   task in ADR-0109. A flow above it is shortened first, or carries its reason in its note, as the fee
   flow does. The five counts are then added to this record under a dated line.

| Flow | Declared | Counted | Not counted before |
|---|---|---|---|
| Change an item's price and publish it | 7 | 8 | group |
| Check whether a shop is online | 1 | 1 | none |
| Provision a new store | 6 | 7 | group |
| Replace a store's machine | 4 | 6 | group, row menu |
| Publish one menu to a cohort | 6 | 7 | group |
| Acknowledge a firing alert | 2 | 2 | none; read from the source, as the replay skips it |
| Turn a capability off | 5 | 6 | group |
| Add a fee, try it and publish it | 8 | 9 | group |
| Run one package version everywhere | 3 | 5 | heading, group |
| Publish a new package's first version | 4 | 6 | heading, group |
| Roll back to an earlier version | 3 | 5 | heading, group |
| Let each store choose its version | 3 | 5 | heading, group |
| Choose the version one store runs | 2 | 4 | heading, group |
| See why a store waits for its version | 1 | 3 | heading, group |
| See which stores are on the poll alone | 1 | 3 | heading, group |
| Rotate a partner's API key | 3 | 5 | heading, group |
| Give an option a price of its own | 6 | 7 | group |
| Change one setting and make it live | 5 | 6 | group |
| Make a channel follow dine-in | 6 | 7 | group |

**2026-12-29, the five routine flows (decision 5)**, counted in the browser: apply everything pending
2, approve a correction request 3, archive a role 4, correct an e-invoice 6, add a person, give them a
role and publish it to the store 9. The last is above the create ceiling of 4 after one step was taken
out (the person just added is already chosen in the assign form); its note says why.

## Consequences accepted

- **UX:** nothing changes on a screen. The true cost of the screens under **Kỹ thuật** shows, and a
  change that hides a daily screen under a heading now fails the gate.
- **Multi-country:** nothing depends on a country.
- **Performance:** none; the replay makes the clicks it already made, and five more flows.
- No `pos-proto`, event, permission, route or setting change.
