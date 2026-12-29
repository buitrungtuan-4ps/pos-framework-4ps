---
kind: added
---
- **A store says when a bill is taxed: `locale.tax_point`** (ADR-0355). Under `TAX_POINT_SETTLED`, the default, an unpaid
  bill whose tax rates have changed since it opened is refused payment (`BILL_RATES_CHANGED`) until somebody takes
  the new rates with `POST /api/bills/{id}/retax`. Under `TAX_POINT_BILL_OPENED` the bill keeps the rates it opened
  with. A bill already paid in part keeps its rates. Which moment the law asks for is for the accountant of each
  country to confirm.
