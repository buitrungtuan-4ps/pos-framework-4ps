---
kind: added
upgrade_note: A new tenant, and `POST /admin/role-presets` for an existing one, now writes eight presets instead of six: the Country Manager and Branch Manager presets, each granting at a store what the store manager does, are added beside the existing six, whose ids, names and grants are unchanged.
---
- **The standard role set ships built in.** Super Admin, Admin, Country Manager, Branch Manager,
  Store Manager, Store Leader, Store Cashier, Store Service, Kitchen and Viewer, each built on the
  existing console roles and store presets, are listed by `GET /admin/standard-roles` with their
  default scope and the permissions they grant; every tenant gets the Country Manager and Branch
  Manager presets beside the six it had (ADR-0294 decision 1).
