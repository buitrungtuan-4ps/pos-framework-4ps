---
kind: changed
---
- **A webhook no longer says which member of staff did something** (ADR-0361). Each event arrives without
  `employee_id`, without any payload field ending in `_employee_id`, and without `chain`. The device and the shift
  are still sent.
