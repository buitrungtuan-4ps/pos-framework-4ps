---
kind: changed
---
- **The till starts faster from a cold cache: its rare screens load when first opened.** Store
  setup, pairing, claiming a box, Devices, Shift, and the kitchen board and the pass are no longer in
  the till's first download (21 kB gzip less); a cold boot to the floor is about a ninth faster at a
  4× slowed CPU, and a warm reload is unchanged. A screen that cannot be loaded says so with **Try
  again** and **Reload** instead of drawing nothing.
