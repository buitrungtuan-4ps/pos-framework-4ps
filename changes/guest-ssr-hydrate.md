---
kind: changed
upgrade_note: "Codes printed before this release keep working at `/qr/#t=`, without the menu drawn by the cloud. Print each store's QR sheet again to give guests the faster page."
---
- **The guest page keeps the menu the cloud drew instead of drawing it again.** At a store address
  the menu is on screen with the page itself. The page keeps it until the table's own menu read
  answers, then switches on the Add buttons without redrawing anything when the menu is the same.
  The category chips are now links to their headings, so they work before the page's scripts have
  loaded. The guest page's own files may now weigh 18,841 bytes gzip. (ADR-0330, ADR-0332)
- **The table QR sheet prints each store's own address.** New codes open
  `/qr/s/<store>/#t=<token>`, where the menu comes with the page. `GET /admin/floor/qr` gains
  `guest_path` (additive). (ADR-0330)
