---
kind: changed
upgrade_note: The console's focus ring no longer follows `--accent`. A fork that set `--accent` and expected the console's ring to match now gets the blue `--focus`, which a fork does not override; nothing else a fork set changes.
---
- **The console's focus ring is blue, not red.** It used the brand accent, the same red as an
  error, so a focused field looked like a field in error. A new `--focus` token draws every ring in
  the console, in both themes, and `pnpm contrast` holds it at 3:1 against every ground it sits on
  and well away from the error red.
