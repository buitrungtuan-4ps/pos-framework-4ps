---
kind: security
upgrade_note: New optional `cloud.toml` key `webhook_allowed_hosts` (a list of host names, IP literals or `*.example.com` patterns). Absent or empty keeps today's behaviour; a malformed entry refuses the boot. Once set, webhook endpoints registered earlier for a host not on the list stop receiving deliveries (their cursors are kept) until the host is listed or the endpoint deleted.
---
- **A deployment can limit which hosts webhooks are sent to** (ADR-0287). With
  `webhook_allowed_hosts` in `cloud.toml`, `POST /admin/webhooks` refuses any other host with
  `400` and `WEBHOOK_HOST_NOT_ALLOWED`, and the dispatcher skips an endpoint whose host is not
  listed, leaving its cursor where it was. The SSRF rules still apply first; the list only narrows
  them. Empty, the default, keeps any public HTTPS host allowed.
