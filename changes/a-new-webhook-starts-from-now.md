---
kind: changed
upgrade_note: A webhook registered from now on is sent the events that follow its registration. Set `include_past_events` (in the console, tick "Send the store's past events too") to have it sent the store's history first.
---
- **A new webhook starts from now, and its changes are in the audit trail.** It is sent the store's past
  events only when the person who registers it asks for them. Registering, re-enabling and deleting a webhook
  each leave an audit entry with the receiver's host, never its URL or its signing secret.
