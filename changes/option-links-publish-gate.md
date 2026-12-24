---
kind: added
upgrade_note: A menu that uses option prices, a group pricing mode, preset notes or per-item group rules (ADR-0291) is published only to stores that have reported release 0.15.0 or later; update a store before publishing such a menu to it.
---
- **A menu with option prices goes only to a store that can read them.** Publishing it to a store
  on an older release is refused `409` naming the release it needs (a group publish skips that
  store with the same reason), so no store charges an option at the wrong price. Menus without
  option prices publish as before.
