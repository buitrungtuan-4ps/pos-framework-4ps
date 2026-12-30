---
kind: changed
upgrade_note: The hours a store takes QR orders in are two new settings, `qr.open_from_minute` and `qr.open_until_minute`, both 0 by default, which is always open. The old opening hour, closing hour and time zone offset are no longer read, and `PUT /admin/config/qr` refuses a body with `business_hours`; set the two settings where a store had hours.
---
- **QR ordering opens and closes to the minute, on the store's own clock.** A store can open at 10:30, and the
  hours follow a change to summer time by themselves. They are two settings, for the chain, a brand, a group or
  one store, and the console says what they come to for the store in view.
