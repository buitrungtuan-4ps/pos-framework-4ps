---
kind: added
---
- **A till page from another origin that is older than its store server says it needs an
  update.** A page served from somewhere other than the store server it talks to is not offered
  Reload, because a reload would not fetch the store server's version. Where the reload offer
  would show, it now reads that this version of POS App needs an update, with Later alone. It
  never blocks a sale.
