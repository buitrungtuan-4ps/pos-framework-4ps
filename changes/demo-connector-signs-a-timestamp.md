---
kind: security
upgrade_note: A sender to the sandbox delivery.demo connector should send x-demo-timestamp (Unix seconds) and sign "<timestamp>.<body>"; a body-only signature is still accepted, but only while the order's placed_at_ms is within 24 hours of the cloud's clock.
---
- **A captured delivery webhook can no longer be replayed later.** The sandbox `delivery.demo`
  connector checks a signed `x-demo-timestamp` and refuses a webhook more than five minutes off,
  and a body-only signature is accepted only for an order placed within the last 24 hours
  (security finding V2, ADR-0283).
