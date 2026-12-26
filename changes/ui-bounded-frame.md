---
kind: changed
---
- **The till's page no longer scrolls; each screen scrolls under a status bar that stays put**
  (ADR-0321 decision 1). The till's frame is the screen's height, with the status bar and any
  banner pinned at the top and the screen below them scrolling inside itself, so the status bar
  and a banner saying the till is offline or superseded are on screen however far down a list
  has been scrolled. The order screen is drawn on the new frame; every other screen scrolls as it
  did.
  On a frame shorter than 30rem (a phone on its side) the page still scrolls, the status bar with
  it, because the status bar, the closed bill bar and a row of the menu do not fit between them.
  The gallery (`/__kit`) gains a specimen for each of the kit's four frame parts, `AppFrame`,
  `Screen`, `ScrollRegion` and `ActionBar`, with their committed baselines (ADR-0329).
