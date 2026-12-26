---
kind: added
---
- **The cloud can serve the guest page with the menu already drawn in it.** A store address,
  `/qr/s/{tenant}.{store}.{tag}/`, answers the guest page's shell with the store's public menu
  drawn in: categories, dishes and prices, in the page's language, with prices drawn exactly as the
  page's shared money formatter draws them. The address names no table, and the table's token stays
  in the fragment. The address is signed, and a bad reference or a store not taking QR orders gets
  the plain page. Printed codes do not use it yet. (ADR-0330)
