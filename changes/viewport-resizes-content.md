---
kind: changed
---
- **The till and the guest page make room for the soft keyboard** (ADR-0321 decision 10). Both
  viewports ask for `interactive-widget=resizes-content`, so the till's frame shrinks with the
  keyboard on a browser that honours it. Where a WebView ignores it, the till sets `--frame-block`
  to the visible height while the keyboard covers the page, so its frame still ends above the keys.
  A new replay runs the visibility invariant on a phone with the keyboard open.
