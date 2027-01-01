---
kind: fixed
upgrade_note: "Allocating an e-invoice symbol and correcting an invoice answer `422` with `TIMEZONE_NOT_PUBLISHED` for a store that has published no timezone."
---
- **The cloud dates an e-invoice by its store's calendar** (ADR-0391). A symbol allocated on the morning of 1 January
  in Vietnam names the new year, a correction approved before 07:00 carries that day's date and not the day
  before, and the alert for invoices not with the provider counts to the end of the store's own day.
