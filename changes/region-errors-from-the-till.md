---
kind: added
---
- **A till tells its edge when a part of its screen fails to draw.** Each time a region shows its
  error state with Try again, the till counts it under the region's component id and, at most
  once a minute, sends the minute's counts to `POST /api/region_errors`, fire-and-forget: never
  awaited by a tap or a render, no retry, no queue, dropped on failure. Nothing changes on screen
  (ADR-0335).
