---
kind: added
---
- **An API key can be rotated without a gap** (ADR-0287). `POST /admin/api-keys/{id}/rotate`
  (permission `console.apikeys.manage`, Owner and Admin) issues a replacement with the same tenant,
  store, scopes, partner label and networks, returns its token once, and lets the old key keep
  working for `overlap_hours` (0 to 168, default 24); an existing earlier expiry is kept, never
  extended. A revoked or expired key answers `409`: issue a new one instead. Audited as
  `api_key.rotate` with both ids and the overlap, never the token.
