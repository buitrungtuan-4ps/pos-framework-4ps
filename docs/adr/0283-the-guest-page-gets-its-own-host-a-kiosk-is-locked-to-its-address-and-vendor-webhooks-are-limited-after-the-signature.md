# ADR-0283 — The guest page gets its own host, a kiosk is locked to its address, and vendor webhooks are limited after the signature

**Status** Accepted 2026-12-16 under the owner's approval of Phase 8 (2026-12-16) · **Owner** @maintainers-security ·
**Date** 2026-12-16 · ISO plan item B7 (Annex A 8.26) · Extends
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md) and
[ADR-0083](0083-integration-doctrine.md) · Relates to
[`security-review-overhaul.md`](../security-review-overhaul.md) findings G1, K2, V1 and V2,
[ADR-0090](0090-tls-postures.md), [ADR-0201](0201-the-till-runs-on-every-device-class.md)

## Context

The overhaul's security review left four findings open:

- **G1 (Medium).** `/qr/` and `/v1/qr/*` are served on the console's host. A script-injection bug
  in the guest page would run on the console's origin, where the browser sends the console's
  session cookie. The review called the fix "a deployment decision", but no setting exists to
  make it.
- **K2 (Medium).** A kiosk's device token sits in a browser the public touches. Someone who copies
  it can use the kiosk's scope from another machine on the store's network.
- **V1 (Low).** Each vendor connection's budget (20 a second) is charged before the signature is
  checked, so anyone who knows the URL can spend it and delay the real vendor.
- **V2 (Low).** The demo connector signs the body alone, so a captured webhook can be replayed.

## Decision

1. **G1: `guest_host` in `cloud.toml`.** When it is set (for example `order.example.com`):
   - on that host `pos_cloud` serves only `/qr/*`, `/v1/qr/*` and `/healthz`; anything else is
     `404`;
   - on any other host, `GET /qr/` and its assets answer `308` to the same path on `guest_host`.
     A browser keeps the URL fragment across the redirect, so table codes already printed with
     the console's address keep working. `/v1/qr/*` on another host is `404`;
   - `GET /admin/floor/qr` adds `guest_origin` (additive), and the console prints new codes with
     it.
   The console's cookie is host-only (`__Host-`, no `Domain` attribute), so the guest host never
   receives it. Because the two hosts are usually one *site*, `SameSite=Strict` alone would still
   let a script on the guest host send the console a body-less `POST`; so a `/admin/*` request
   other than `GET` or `HEAD` whose `Origin` is the guest host's is refused `403`. Unset, nothing
   changes. Caddy serves the extra host from `GUEST_DOMAIN` in
   `secrets/caddy.env`, with a certificate of its own in every TLS mode. Default for a new
   deployment: off, because it needs a DNS name the deployer owns; the runbook asks for it before
   a pilot.
2. **K2: a kiosk is locked to its network address.** The store server remembers, per kiosk-bound
   device, the address of the first request it makes after the store server starts or the device
   is bound. A later request with that device's token from another address is refused `403`
   `KIOSK_DEVICE_MOVED` (a new error code, additive), and the store server logs the device id,
   never the address. A person with `admin.device.manage` releases the lock by binding the device
   again, which the till's Devices screen already does. The lock is in memory, one entry per
   paired device: a restart clears it and the next request locks it again. A kiosk on a DHCP
   lease should have a reserved address; the guide says so. Where the store server sits behind a
   proxy (ADR-0110 hosted placements) every request has the proxy's address and the lock does
   nothing; it is a control for the store LAN. POS Desktop's kiosk mode keeps its release builds
   without developer tools; hardware gate P13 still proves the Windows lockdown.
3. **V1: two limits.** Before the signature, the cloud's pre-authentication throttle (the one
   `/sync` and `/activate` use) charges `/connectors/*` per client address, 100 a second, so a
   prober spends only its own budget. After the signature verifies, the connection is charged its
   20 a second. A forged request never touches the connection's budget.
4. **V2: the demo connector signs a timestamp.** When `x-demo-timestamp` (Unix seconds) is sent,
   `x-demo-signature` covers `<timestamp>.<body>`, and a timestamp more than 300 seconds from the
   cloud's clock is refused `401`. Without it, the body-only signature is still accepted, so no
   existing sandbox sender breaks, but only while the order's own signed `placed_at_ms` is within
   24 hours. ADR-0083's checklist for a real connector gains the line: *check the vendor's
   timestamp or nonce wherever the vendor sends one, and refuse outside a stated window.*

## Consequences

- G1 closes once a deployment sets `guest_host`; the security review records it as fixed in code
  and the pilot checklist carries the setting.
- K2 is reduced from "any machine on the LAN" to "a machine that takes over the kiosk's address".
  It stays Medium until P13 proves the Windows lockdown.
- V1 and V2 close. A vendor that sends a body-only signature for an order older than 24 hours is
  refused; the demo connector is a sandbox, and the window is in the connector's guide.
- Error codes and the `guest_origin` field are additive; no route, event or permission changes.
