# ADR-0342 — Turning a capability off for a store takes five clicks, from the Features group

**Status** Accepted 2026-12-28 (the owner delegated step 4.9 decisions to the reviewer); its
number is restated by [ADR-0378](0378-the-console-click-gate-counts-menu-headings-and-row-menus.md) on 2026-12-29 (6,
once the menu heading is counted; no screen changed) · **Owner** @maintainers-architecture · **Date** 2026-12-28 · Supersedes
[ADR-0323](0323-settings-are-authored-then-published.md) decision 8's "no rise in the console step
gate" for the task *Turn a capability off for a store and publish it* · Relates to
[ADR-0331](0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md),
[ADR-0338](0338-making-one-setting-live-takes-five-clicks-the-fifth-is-the-review.md),
[ADR-0109](0109-counting-the-taps-an-operator-makes.md)

## Context

- The console step gate (`dashboard/scripts/step-tasks.mjs`) declares *Turn a capability off for a
  store and publish it* at **3**: the Configuration entry, a preset, Publish, on the capability card
  of `screens/Config.tsx`, which publishes on the press.
- It really costs **4**: Configuration sits under the collapsed **Kỹ thuật** heading, which the
  browser half of the gate opens without counting it (`tests/replay.spec.mjs`, `openNavGroupFor`).
- Since step 4.3 the same form is the Settings area's **Features** group (ADR-0331 decision 8). It
  saves the store's draft of `capabilities` with `publish: false`, and the group's draft row applies
  it. From the nav that is **5**: the Settings area, the Features group, a preset, Save draft, Apply.
- ADR-0323 decision 8 removes an old screen only "with no rise in the console step gate". Step 4.9
  removes the card, so the gate would rise from 3 (really 4) to 5. A save-and-apply on the card
  reaches 4 only by keeping a second, publish-on-press path, and 3 not without a sidebar special case.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the direct-publish card in Configuration beside the Features group | Two places to switch a capability, one of them skipping the draft that a second admin can see |
| B | **Accept 5 from the Features group; the card goes** | One click more than the old path's real cost |
| C | A "save and apply" on the Features group (4) | Applies without the draft row that shows who saved what, and a draft saved by someone else would go live unseen (ADR-0338 decision 3's reason) |

**B.**

## Decision

1. **Turning a capability off for a store takes 5 clicks**, from the Features group: the Settings
   area, the group, a preset (or a switch), Save draft, Apply on the group's draft row. The step
   gate declares 5. ADR-0323 decision 8's "no rise" is superseded for this task only.
2. **5 is the ceiling.** It may fall, never rise.
3. **The extra click separates saving from applying**, so a draft survives a reload and a second
   admin sees it, with who saved it and when, before it goes live (ADR-0331 decisions 4 and 5).
4. **The direct-publish capability card leaves Configuration.** The component stays: the Features
   group draws it. The draft row shows what Apply changes as soon as the group opens.
5. No API change: `PUT /admin/config/capabilities` keeps publishing when `publish` is not sent, for
   older clients and scripts. ADR-0323 itself is not edited, except its status line.

## Consequences accepted

- **UX:** one click more than the old path really cost, and one place to switch a capability; the
  draft and its diff are visible before Apply.
- **Multi-country:** nothing depends on a country; the flags, presets and words come from the
  catalogue and translation keys as before.
- **Performance:** none measurable; the group reads the catalogue and the effective config it
  already read, plus one preview when a draft exists.
- No `pos-proto`, event, permission, route or setting change.
