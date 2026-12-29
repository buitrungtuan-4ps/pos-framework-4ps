---
kind: fixed
---
- **An event that reaches the cloud late is sent to webhooks and shown in the custom-data reports.** Both read a
  store's events in the order they arrived. They passed over an event whose id was below the last one they
  had read, as after a connection was restored or a clock was set back.
