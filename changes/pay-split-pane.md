---
kind: changed
upgrade_note: "The default package's `pay` screen gains a terminal variant whose `screen_frame` is `full` wide instead of `narrow`, for its two panes. A published package that declares its own `pay` screen is drawn as before."
---
- **On a terminal the pay screen is two panes, and Take cash is its action bar.** The amount, split,
  tip and company invoice are on one side, the cash keys, Other amount's pad, card and QR on the
  other, and Take cash spans the foot of the screen on every device class. A phone and a tablet keep
  one column in the order they had. The kit gains `SplitPane` (migration step 3.2). Kit baseline
  added for it.
