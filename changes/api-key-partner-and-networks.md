---
kind: security
upgrade_note: Migration 0115 adds two columns to `api_keys` (`label`, nullable; `allowed_networks`, an empty array by default). Existing keys keep no label and any address, so nothing changes until an Owner or Admin pins a key. The `/admin/api-keys` request and listing gain `label` and `allowed_networks` (additive). A key pinned to networks is refused from elsewhere with `403` and the detail `API_KEY_NETWORK_REFUSED`; check `trusted_proxy_hops` matches the proxies in front of the cloud, or a pinned key sees the proxy's address.
---
- **An API key names the partner it is for and can be pinned to the networks it is used from**
  (ADR-0287). `POST /admin/api-keys` takes `label` (1 to 80 characters, an organisation or system,
  never a person) and `allowed_networks` (at most 32 CIDR blocks or single addresses, IPv4 or IPv6;
  empty means any address); the listing returns both, networks in canonical `address/prefix` form,
  and the audit entry records them. One layer over the cloud refuses a **valid** key used from
  outside its networks with `403` and `API_KEY_NETWORK_REFUSED`; a bad key still gets the usual
  `401`, so the check reveals nothing, and store device credentials are not affected.
