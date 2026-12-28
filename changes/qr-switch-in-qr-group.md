---
kind: changed
upgrade_note: QR ordering's switch moved from the console's Channels & payments screen (/channels) to Settings, the QR ordering group (/settings?node=qr), where it is saved as a draft and applied; /channels still opens and now holds only the allowed origins, titled Allowed origins. No API change.
---
- **QR ordering's switch is in Settings, beside its limits.** The Settings area's QR ordering group
  (formerly QR ordering limits) holds the switch above the limits; it is saved into the store's
  Features draft and applied from there, and the Features form and the QR switch merge their
  switches into that one draft, so neither overwrites the other's. The old Channels & payments
  screen holds only the allowed origins, titled for them (UI standard v2 step 4.9).
