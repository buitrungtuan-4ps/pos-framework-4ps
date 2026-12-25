---
kind: added
upgrade_note: "`number_format` (on a country pack, on the published `locale` node and on `GET /api/locale`) gains two optional fields, `currency_symbol` and `symbol_position` (`SYMBOL_POSITION_UNSPECIFIED`, `_BEFORE`, `_BEFORE_SPACED`, `_AFTER`, `_AFTER_SPACED`). Both are left off the wire while absent, and `PROTOCOL_VERSION` does not move. An older edge ignores them; an edge under an older cloud, or a till under an older edge, reads them absent and writes money with the ISO code before the amount. Roll the cloud out before the edge rings, as usual."
---
- **A country pack says which symbol its currency is written with, and where** (ADR-0322). The
  Vietnamese pack publishes `₫` after the amount, so a store's money reads `49.000₫`; the Japanese,
  Indian and reference packs name no symbol yet and keep the ISO code before the amount. The edge
  applies both fields from the `locale` node and serves them on `GET /api/locale`. No screen and
  no receipt reads them yet: the till, the console and the guest page adopt the shared formatter in
  their own changes, and the receipt keeps its ISO code.
