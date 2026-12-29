# ADR-0338 — Making one setting live takes five clicks, and the fifth is the review

**Status** Accepted 2026-12-27 under the owner's decision of 2026-12-27; its number
is restated by [ADR-0378](0378-the-console-click-gate-counts-menu-headings-and-row-menus.md) on 2026-12-29 (6, once
the menu heading is counted; no screen changed) · **Owner** @maintainers-architecture · **Date** 2026-12-27 · Supersedes
[ADR-0323](0323-settings-are-authored-then-published.md) decision 5's click rule (one change costs
no more clicks than before, and the count may not rise) · Relates to
[ADR-0326](0326-the-settings-node-is-previewed-not-batch-published.md),
[ADR-0109](0109-counting-the-taps-an-operator-makes.md)

## Context

- ADR-0323 decision 5 offers "Apply this change" on a single row of the review, "so making one
  change live costs no more clicks than today", and says the console step gate's count "may not rise".
- Before step 4.2 the change was **4** clicks: the Settings area, Đổi ở Cài đặt chung, the value, and
  Save and publish, which published on save. In the Settings area it is **5**
  (`dashboard/scripts/step-tasks.mjs`, *Change one setting in the Settings area and make it live*):
  the area, the value, Lưu (saves, publishes nothing), the review from the bar, and Áp dụng thay đổi
  này on that row. The gate already holds 5. The per-setting publish buttons stay on Shared settings
  (decision 8) so the old 4-click path still exists there.
- The extra click is the review. It is the step that shows old → new and **who saved it, and when**,
  before anything goes live (decision 3), because applying `(settings, store)` makes live every value
  saved at that scope, other people's included.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **Accept 5; the review is the fifth click** | One click more than the old screen for a single change |
| B | A 4-click "save and apply" on the row, offered only when it is the sole pending change at that scope | A button that appears and disappears with other people's edits: a conditional control, a mode the admin cannot predict |
| C | A 4-click "save and apply" always | Would make other admins' pending values live without showing them, which decision 3 forbids |

**A.**

## Decision

1. **Making one setting live from the Settings area takes 5 clicks**, the fifth being the review's
   apply on that row. ADR-0323 decision 5's sentences "so making one change live costs no more
   clicks than today" and "it may not rise" are superseded by this.
2. **5 is the ceiling from here.** The console step gate keeps the task at 5; it may fall, never
   rise. ADR-0323 decision 8's "no rise in the console step gate" before an old screen is removed is
   measured against 5.
3. **No shortcut that skips the review**, conditional or not. A setting in another group still costs
   one more click to open it, as today.
4. ADR-0323's other decisions stand, including the rest of decision 5 (one area, one scope picker,
   one «Xem & áp dụng», "Apply this change" per row). ADR-0323 itself is not edited, except its
   status line, which points here.

## Consequences accepted

- **UX:** one click more than the old Save and publish, for a review that names every value about to
  go live and who saved it. One rule for one button: the apply never changes with what others saved.
- **Multi-country, nothing hardcoded:** the count is the same at every scope, Country included
  (ADR-0318); the review's words are translation keys; nothing depends on a country or a setting.
- **Performance:** no change; the review already reads the preview ADR-0323 decision 2 derives.
- When the old screens go (decision 8), the 4-click path goes with them, and 5 is what every admin
  pays.
- No API, `pos-proto`, event, permission or setting change.
