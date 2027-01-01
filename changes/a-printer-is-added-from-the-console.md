---
kind: added
upgrade_note: "A new route, `POST /admin/devices/printers`, creates a pending printer proposal; it needs `console.devices.manage` and is audited as `device_printer.create`."
---
- **A printer is added from the console.** Devices & activation has **Add a printer**: its name and its
  address, then how it is attached and what it prints. Until now a printer could be named only by a call with
  the store's API key, so a new store had no way to print a receipt.
