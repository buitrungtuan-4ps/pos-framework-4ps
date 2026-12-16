---
kind: security
upgrade_note: A kiosk is now locked to the network address of its first request after the store server starts or after it is bound; give kiosks a DHCP reservation. A kiosk refused with KIOSK_DEVICE_MOVED is moved by a manager signing in on it and binding it again on This device.
---
- **A kiosk's token copied to another machine no longer works.** The store server locks each
  kiosk to its network address and refuses the kiosk's sign-in and actions from any other address
  (`KIOSK_DEVICE_MOVED`); the kiosk screen tells staff to ask a manager to bind it again
  (security finding K2, ADR-0283).
