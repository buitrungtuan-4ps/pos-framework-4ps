---
kind: added
---
- **The cloud serves its public API reference as a page at `GET /v1/docs`** (ADR-0287). It is
  rendered on the server from the same document as `/v1/openapi.json`: each `/v1` operation with its
  parameters, the scope its API key needs, its request body and status codes, the schemas, and how
  to verify a webhook's `pos-signature`. No script and nothing loaded from another origin; public
  like the JSON, and it carries no tenant data.
