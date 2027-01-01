---
kind: changed
upgrade_note: "`rollup_days` gains the generated columns `currency_code`, `bills` and `net`, kept in its key's index."
---
- **Comparing a chain's stores reads about eighteen times faster**, and a console that shows it reads the
  figures again only when a figure moved, not for every store's heartbeat (ADR-0385).
