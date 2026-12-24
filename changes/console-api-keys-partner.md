---
kind: added
---
- **POS Console → API keys names the partner, pins networks, rotates and links the reference**
  (ADR-0287). A new key needs "Who holds this key?" (the partner organisation or system, never a
  person) and can list allowed networks, one CIDR block per line. Each row shows the partner and
  its networks ("Any address" when none). **Rotate** asks how long the old key keeps working (none,
  1 hour, 1 day, 3 days or a week) and shows the replacement once, like a new key. A link opens
  the partners' API reference at `/v1/docs`. Strings in English, Vietnamese and Japanese.
