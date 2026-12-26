---
kind: changed
---
- **The guest page's own files may weigh 18 kB gzip.** The test that holds the page's shell,
  scripts and styles now allows 18,432 bytes gzip instead of 15,360, room for the shared money
  formatter and the cart, count and category work that follow. The ceiling only falls from here
  (ADR-0327, amending ADR-0324 decision 2).
