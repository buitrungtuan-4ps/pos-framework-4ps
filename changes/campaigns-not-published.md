---
kind: changed
upgrade_note: "The cloud refuses to publish, schedule or release the `campaigns` node and to mint voucher codes with `409` (`CAMPAIGNS_NOT_APPLIED`), because no store applies them yet. A scheduled publish of campaigns that is still pending is cancelled with that reason."
---
- **HQ can no longer publish a campaign that no till applies.** A happy hour could be published and
  shown as live while every guest paid full price. The campaigns HQ has written are kept (ADR-0366).
