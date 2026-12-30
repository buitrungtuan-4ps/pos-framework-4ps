---
kind: changed
---
- **The Stores, Fleet and Updates tables read twelve stores at a time** (ADR-0098). Their search and
  sort are asked of the whole chain on the server, and the 15-second re-read of the fleet costs the
  same at a thousand stores as at ten. A search that finds nothing now says so, where it said the list was empty.
