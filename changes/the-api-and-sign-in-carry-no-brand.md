---
kind: changed
---
- **The APIs and console sign-in carry no brand** (ADR-0274). The OpenAPI documents are titled
  "POS Cloud API", "POS Console API", "POS Store Server device API" and "POS Store Server till API";
  a new authenticator enrolment is labelled "POS" (entries already enrolled keep working, since
  the label is not part of the code); the placeholder pages read "POS Console" and "POS Store
  Server".
