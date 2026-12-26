---
kind: changed
upgrade_note: "Codes printed before this release keep working at `/qr/#t=`, without the menu drawn by the cloud. Print each store's QR sheet again to give guests the faster page; the sheet names the tables still in use with an old code."
---
- **The guest page keeps the menu the cloud drew instead of drawing it again.** At a store address
  the menu is on screen with the page itself. The page keeps it until the table's own menu read
  answers, then switches on the Add buttons without redrawing anything when the menu is the same.
  The category chips are now links to their headings, so they work before the page's scripts have
  loaded. The guest page's own files may now weigh 18,944 bytes gzip. (ADR-0330, ADR-0332)
- **The table QR sheet prints each store's own address, and names tables whose old code is still
  in use.** New codes open `/qr/s/<store>/#t=<token>`, where the menu comes with the page. When a
  guest opens an old `/qr/#t=` code, the console's QR sheet lists that table for 14 days and asks
  for the sheet to be printed again. `GET /admin/floor/qr` gains `guest_path` and, per table,
  `old_address_seen_time` (both additive). (ADR-0330, ADR-0332)
