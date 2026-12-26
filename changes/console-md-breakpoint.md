---
kind: changed
---
- **The console's `md` breakpoint is one token.** `--breakpoint-md` (48rem, Tailwind's stock `md`)
  is declared in the console's stylesheet, and the list table's switch to cards on a narrow screen
  reads it instead of its own copy of 768px, so the two cannot drift. Nothing moves on screen.
