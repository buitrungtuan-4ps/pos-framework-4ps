---
kind: added
---
- **ADR-0288, accepted: a display category may have a parent.** The till's menu layout becomes one
  tree of any depth up to four levels, authored with a parent on each display category; a cycle or a
  fifth level is refused when it is saved. Older tills keep seeing every button at two levels. Menu
  inheritance chains are limited to eight menus. The code follows in its own changes.
