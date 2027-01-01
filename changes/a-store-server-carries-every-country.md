---
kind: fixed
upgrade_note: "`pos-edge` enables `country-vn`, `country-jp` and `country-in` by default. A store with no country published refuses to open a bill with `409 COUNTRY_NOT_PUBLISHED`. `GET /api/menu` gains `country_standing`."
---
- **Every store server applies its own country's rules** (ADR-0390). Released store servers were built without any
  country, so a Vietnamese till took any tax code and a Japanese bill rounded its tax by class. One store server now
  carries Vietnam, Japan and India, and the country published for the store chooses the one that acts. A store with
  no country opens no bill, and one whose release lacks its country sells and says so, on every screen.
