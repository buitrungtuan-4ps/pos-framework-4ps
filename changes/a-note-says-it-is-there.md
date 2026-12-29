---
kind: removed
upgrade_note: "`POST /api/tables/{id}/lines` and `POST /api/orders/{id}/lines` no longer read `note_present`: a line has a note when it carries `note`. The events are unchanged."
---
- **A line has a note only when it carries one.** The flag a device could send without the text is
  gone, so the kitchen is never told of a note nobody can read.
