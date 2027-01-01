---
kind: fixed
upgrade_note: "`GET /api/menu` gains `may_ask_hq_correction`."
---
- **A guest's QR order shows its table as occupied at once.** Every till drew the table as free until it
  reloaded, so a server could try to seat other guests there. A refused order gives the table back.
- **The till offers to ask HQ about an invoiced bill only where the store allows it.** On a store where only HQ
  corrects such a bill, the till says where HQ does it.
