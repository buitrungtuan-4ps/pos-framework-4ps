---
kind: fixed
---
- **A store server whose clock went back still writes after its own log.** At each start it continues its event
  numbers from the last one it stored, so nothing it sells next is passed over in reports, webhooks or
  e-invoices. It also reports in its log when the clock is well behind the last event. (ADR-0349)
