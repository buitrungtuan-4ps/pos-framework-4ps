---
kind: changed
---
- **The console's `lg` breakpoint is one token.** `--breakpoint-lg` (64rem, Tailwind's stock `lg`)
  is declared in the console's stylesheet beside `--breakpoint-md`, and the Settings area's switch
  to the list beside the open group reads it, still with a fine pointer, instead of its own copy of
  1024px, so the two cannot drift. Nothing moves on screen.
