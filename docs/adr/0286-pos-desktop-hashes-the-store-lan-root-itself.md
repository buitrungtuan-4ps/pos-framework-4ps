# ADR-0286 — POS Desktop hashes the store-LAN root itself, with `sha2`

**Status** Accepted 2026-12-22 under the owner's review and approval (Q5) · **Owner** @maintainers-edge ·
**Date** 2026-12-21 · ISO plan A7 · Extends
[ADR-0281](0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md) decision 8 · Relates to
[ADR-0147](0147-pos-station-is-a-tauri-shell-over-the-edge.md), [`AGENTS.md`](../../AGENTS.md) §2

## Context

ADR-0281 decision 3 has POS Desktop add the store-LAN root to the user's trust store after pairing and
pin it for its own calls, once the person has compared its fingerprint with POS Console → Devices.
POS Desktop downloads the root over the pairing connection, which is plain HTTP. A fingerprint the
store server sends beside the root proves nothing: whoever can replace the root on the wire can
replace the fingerprint with the real one from the Console. Only a fingerprint POS Desktop computes
from the bytes it will trust is worth comparing. `apps/pos-station` has no hash function today.
Decision 8 names the dependencies for `pos-cloud` and `pos-edge` only.

## Options considered

1. **`sha2` as a direct dependency of `apps/pos-station`** (chosen). It is already in the app's
   `Cargo.lock` through Tauri, so no new crate enters the tree; it is pure Rust and only hashes.
2. **`ring`**, also in the lock through `ureq`'s rustls. It works, but it is a whole crypto library
   for one hash, and its build carries C and assembly.
3. **No hash: pin the DER bytes and show no fingerprint.** The pin works, but the person has nothing
   to compare, so a root swapped on the wire at pairing would be trusted and pinned.

## Decision

`apps/pos-station` takes `sha2 = "0.10"` (the version in its lock) as a direct dependency. POS
Desktop computes the SHA-256 of the root's DER itself, shows its short form (the first 16 bytes, as
the Console shows it) for the person to compare, and refuses the root if the store server's
`fingerprint_sha256` differs. It pins the root by that hash. The print agent needs nothing new: it
uses the SHA-256 of the rustls provider it already links. The dependency is listed in
[`docs/guides/pos-station.md`](../guides/pos-station.md) ("Dependencies").

## Consequences

- One more direct dependency in POS Desktop and none in the workspace; `cargo deny` over the
  workspace does not change.
- The fingerprint a person compares is always computed on the device that will trust the root.
