---
kind: changed
upgrade_note: The till's look changes on every store when this release reaches it. Text on the till, the kitchen display and the kiosk is drawn in Noto Sans instead of the device's system font, so line lengths, wrapping and column widths shift slightly, the same on every device. The fonts are in the edge binary (about 331 kB larger) and are served by the edge, so a store needs no internet for them. On the first load after the update a device fetches 36 kB (English) or 50 kB (Vietnamese) once from its edge; for that moment text is drawn in the system font. Japanese text keeps the device's own Japanese font. Nothing needs to be configured.
---
- **The till draws in Noto Sans on every device** ([ADR-0341](../docs/adr/0341-the-till-draws-in-noto-sans-served-by-its-edge.md)).
  It asked for the system font and got Segoe, Roboto, SF or whatever a Linux store PC had: four
  widths for one bill line, and Vietnamese marks drawn four ways. It now uses the console's six
  variable Noto Sans subsets, served by the store's own edge with the release. A device fetches
  only the scripts it paints, `pnpm budget` caps each script's bytes, and the typeface is a token
  (`--font-sans`). Japanese keeps the device's Japanese face.
