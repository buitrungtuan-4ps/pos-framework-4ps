# ADR-0321 — The till's frame is bounded, a tap's result stays in view, and the device class decides the layout

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal (v2, in full;
decisions 2 to 6); superseded in part by
[ADR-0339](0339-a-settled-bill-returns-to-the-floor-when-the-pay-screen-has-nothing-left-to-say.md)
(decision 8's return to the floor: only a settle with nothing left to say returns) · **Owner**
@maintainers-architecture · **Date** 2026-12-25 · Amends
[ADR-0201](0201-the-till-runs-on-every-device-class.md) decision 3 and
[ADR-0312](0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
decision 2 · Builds on ADR-0320 (the UI standard)
· Relates to [ADR-0109](0109-counting-the-taps-an-operator-makes.md),
[ADR-0196](0196-every-act-paints-first-and-money-waits-for-the-edge.md),
[ADR-0204](0204-a-money-act-with-no-answer-is-never-rolled-back-blind.md),
[ADR-0208](0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md),
[ADR-0210](0210-a-role-names-its-home-screen-in-the-package.md),
[ADR-0263](0263-a-line-never-sent-to-the-kitchen-is-removed-without-a-reason.md),
[ADR-0304](0304-the-staff-phone-app-is-pos-desktops-mobile-build-over-the-same-till.md)

## Context

On the till the document scrolls, so on a terminal the order screen's action bar scrolls away with a
long bill (`terminal:static`, `ui/src/screens/Order.tsx`), the combo chooser opens beside the bill
with Send and Take payment still pressable, and the 21st dish is added below the fold of the bill
with nothing in view to say so. Layout follows the viewport width even where the store has
published the device's class (ADR-0201 decision 3 uses the class only to pick a package variant), so
a counter-stand tablet that works as a till gets the tablet layout. The common task "open a table,
order three dishes, pay cash" takes ten taps. Tapping a dish twice adds two lines.

## Options considered

| Topic | Options | Chosen |
|---|---|---|
| Frame | A. Keep document scroll, patch each screen · B. **A bounded frame where only regions scroll** | B. A primary action cannot be off-screen by construction |
| Chooser on a terminal | A. Non-modal beside the bill · B. **Modal over the whole frame, as on phone and tablet** | B. Send and Pay cannot be pressed mid-choice; native `showModal()` gives it |
| Layout source | A. Viewport width · B. Class plus an orientation dimension · C. **Published class for structure and density; container queries for sizing** | C. No `pos-proto` change; a till-like tablet is published `TERMINAL` |
| Repeat tap | A. A store setting · B. **Merge into an identical unsent line** | B. The merge key already answers per-seat service; a setting nobody asked for is a speculative flag |

## Decision

1. **The till's frame is bounded.** The document never scrolls: `AppFrame` is `100dvh`,
   `overflow: hidden`, rows *status bar · banners · screen*; a `Screen` is *header · body · actions*
   and only a `ScrollRegion` scrolls. **`ActionBar`** is a grid row beside the body, never inside a
   scroller; it holds a summary (count, total), at most two secondary actions and one primary, which
   sits at the end side, always. On a terminal the order screen is a `SplitPane` whose bill pane has
   its own pinned totals and actions; on phone and tablet the collapsed bill is the `BillBar`.
2. **Sheets are modal on every device class.** A sheet or dialog is a native `<dialog>` opened with
   `showModal()`, in the top layer, sized to the viewport, header and footer pinned. The **combo
   chooser covers the whole frame on every class, terminal included**: the bill stays readable under
   the scrim but inert. Its Add stays enabled; pressed with a group unsatisfied, it scrolls to that
   group and says what is missing there.
3. **The last changed line stays in view.** When a line is added or its quantity changes, its
   `ScrollRegion` scrolls it into view by the least distance in the same frame and marks it
   `data-changed` (no animation under reduced motion). This is what ADR-0320's visibility invariant
   rule (b) checks.
4. **The device class is a root attribute that decides structure and density.** *Amends ADR-0201
   decision 3:* the published `device_class` also reaches CSS, as `data-device-class` on the root,
   set before first render from, in order, the class published for this device, the last published
   class this device saw (kept in `localStorage`, a display fact, not personal data, so a reload
   before sign-in does not flip the layout), else the width. `tablet:`, `terminal:`, `kds:` and
   `kiosk:` become variants on that attribute. It decides **structure** (split or bar, where a sheet
   attaches, which nav) and **density**, even where the width says otherwise; **sizing inside a
   region** is the region's own container query. A counter-stand tablet that should behave as a till
   is published as `DEVICE_CLASS_TERMINAL`. No orientation dimension is added.
5. **How `side` and `bar` behave.** *Amends ADR-0312 decision 2*, with no property added or
   changed: `bill: side` is a `SplitPane` column whose lines scroll inside it with totals and actions
   pinned, one row per line, chosen by the device class rather than "where the screen is wide
   enough"; `bill: bar` is the `BillBar`, whose sheet keeps Send and Take payment in its footer in
   the same place. `bill_width`, `columns`, `tile_size` and `favourites` are unchanged. The category
   tabs stay pinned.
6. **A repeat tap merges.** Tapping a dish that has an **unsent** line identical in dish, choices,
   note, seat and course raises that line's quantity instead of adding a line; the tile shows a count
   badge ("×2"). Weighed and open-price dishes never merge, and a sent line is never merged into. The
   till chooses between two existing acts (line add and quantity change), so no event, payload or
   protocol changes. It is not a setting.
7. **The bar carries only what a cashier presses every order.** Seats move to the bill header;
   per-course send buttons live in the open bill. `−` at quantity 1 removes an unsent line
   (ADR-0263), so an unsent line has no separate Delete; rare acts go to its row menu. Navigation is
   one `Nav` primitive, role-filtered (ADR-0210), targets ≥ 48 px, its overflow labelled **«Khác»**
   (en "More"). Theme and language leave the status bar for the device menu.
8. **Cash in one tap, back to the floor.** The exact-cash key commits the cash tender in one tap.
   After a bill settles the till returns to the floor plan with a toast **«Đã thanh toán · In lại»**
   that reprints in one tap; Records keeps the bill reachable. A mis-tap is bounded because a money
   act waits for the edge (ADR-0196, ADR-0204) and a settled bill is voided with approval.
9. **Eight taps, from ten,** for *open a table, order three dishes, pay exact cash and be back on
   the floor*. It is declared end to end as one task in `ui/scripts/step-tasks.mjs` and replayed
   (ADR-0109); decision 8's two changes save the two taps, and each lands as its own PR carrying its
   own step-budget change. The existing three-tap cash settle stays the ceiling for a money path.
10. **The virtual keyboard.** Both `index.html` viewports carry `interactive-widget=resizes-content`,
    so the `100dvh` frame shrinks with the soft keyboard and a pinned footer sits above it; where a
    WebView ignores it, the frame reads `visualViewport` height into `--frame-block`. On a coarse
    pointer a sheet focuses its heading, not its first input, unless typing is its purpose. The
    visibility invariant runs once with the keyboard open (PIN, order note, guest search).

## Consequences accepted

- Decision 4 is the one deliberate look change on real devices: a device whose published class and
  width disagree changes layout. It ships alone; if a pilot store is surprised, revert, publish the
  class explicitly, retry.
- The settled screen is gone from the normal path; a cashier who read it reads the toast or Records.
- Merging changes what a second tap does for every store, with no way to turn it off; a store that
  wants two lines changes the note, seat or course.
- On a terminal the bill is inert while a choice is open.
- Replays that read the settled screen or a duplicate line change with the PRs that change them.
  `docs/ui-ux.md` §1.9 describes behaviour as built and changes with each PR; until then it points here.
- No `pos-proto`, event, permission, route or package-property change.
