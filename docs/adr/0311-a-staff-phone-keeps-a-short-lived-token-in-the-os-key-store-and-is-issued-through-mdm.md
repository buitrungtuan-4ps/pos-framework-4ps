# ADR-0311 — A staff phone keeps a short-lived token in the OS key store, and is issued through MDM

**Status** Accepted 2026-12-25 under the owner's decisions 7 and 8 of round 3 (the phone's token in
the Android Keystore / iOS Keychain through a small first-party plugin, short-lived and revocable
from the console; phones distributed and revoked through MDM, with store LAN TLS `REQUIRED`) ·
**Owner** @maintainers-architecture · **Date** 2026-12-25 · Supersedes
[ADR-0231](0231-a-phone-keeps-its-till-token-in-a-store-the-owner-chooses.md) (chooses its option 4)
· Amends [ADR-0304](0304-the-staff-phone-app-is-pos-desktops-mobile-build-over-the-same-till.md)
decisions 4 and 6 · Relates to [ADR-0084](0084-device-authentication.md),
[ADR-0091](0091-durable-edge-auth-state.md), [ADR-0147](0147-pos-station-is-a-tauri-shell-over-the-edge.md),
[ADR-0281](0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)

## Context

ADR-0304 makes the staff phone app POS Desktop's mobile build and left where its device token rests
to ADR-0231, which listed four places and waited on the owner. The token is the phone's bearer
credential for its store's edge (ADR-0084): whoever holds it acts as that device on the store LAN
until it is revoked; a person still signs in with a code and PIN. Today a till token does not
expire, only the edge can revoke it (ADR-0091: "the console cannot list or revoke a store's paired
devices"), and a phone may talk to the store server in cleartext until the store's
`store_lan_tls` is `REQUIRED` (ADR-0304 decision 6). A phone is carried out of the building, lost
and replaced far more often than a till, so each of those three is weaker for a phone than for a
till. The owner decided all three.

## Options considered

| Question | Options | Chosen |
|---|---|---|
| Where the token rests | Webview storage; Stronghold; a community Keystore/Keychain plugin; **our own small plugin** (ADR-0231 options 1–4) | **Own plugin**: hardware-backed, no third-party code |
| How long it lives | Until revoked, as a till's; **a lifetime, renewed on the store LAN, with an outer limit** | **Lifetime + renewal** |
| Who can revoke it | The store's own till (today); **also the console** | **Both** |
| How a phone reaches staff | Public store listing; side-loaded APK; **MDM on store-owned phones** | **MDM** |
| Cleartext on the LAN | Allowed until `REQUIRED` (ADR-0304); **never, for a phone** | **Never** |

## Decision

1. **The token rests in the OS key store, through a first-party plugin.** `apps/pos-station` gains a
   small Tauri plugin of its own, outside the workspace like the app (ADR-0147), behind one Rust
   trait (`get`, `put`, `clear`) that the desktop `keyring` path also implements. On Android a
   non-exportable AES-256-GCM key generated in the Android Keystore (StrongBox where the phone has
   it; no user authentication, because a till has no person to unlock it) encrypts the token in the
   app's private storage. On iOS it is a Keychain generic-password item with
   `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, so it is neither synced nor restored to
   another device. No third-party crate; two native files under owner review.
2. **A phone's token is short-lived.** A manager makes a pairing code *for a phone*
   (`DEVICE_CLASS_PHONE`, chosen by the manager, never claimed by the device). The edge gives that
   phone a token that expires after `devices.phone_token_ttl_hours`, and the app renews it over the
   store LAN before it expires (a new, additive edge route; the new token replaces the old, which
   stays valid only until the new one is first used, so a lost reply does not strand the phone).
   Renewal stops at `devices.phone_pairing_max_days` after pairing; the phone then needs a new
   code. Both are settings in the configuration register at the tenant, brand, store group and store
   scopes, with defaults of **12 hours** and **30 days** (ranges 1–72 hours and 1–90 days). The
   register has no country scope; neither value is a country rule.
3. **The console can revoke a device.** The edge reports its paired devices in the heartbeat (device
   id, class, model, paired, last-seen and expiry times; no person's name; an additive `pos-proto`
   field). POS Console → Devices lists them per store, and **Revoke** adds the device id to a new
   `device_revocations` node published to that store like any node, which the edge applies by
   revoking the token. The till's own revoke stays (ADR-0091), so a store without internet can still
   revoke. Writing it needs the existing `console.devices.manage`; no permission is added.
4. **Staff phones are store-owned and issued through MDM.** The app is distributed only as a private
   managed app: Managed Google Play under Android Enterprise (fully managed device) and an Apple
   Business Manager Custom App on supervised iPhones. The same MDM installs the store-LAN root
   (ADR-0281) as a trusted certificate and the store's Wi-Fi, enforces a screen lock, and wipes a lost
   phone. No public store listing, no side-loaded APK, no personal phone. A lost phone is closed
   twice and independently: MDM wipe, and console revoke.
5. **A phone never speaks cleartext to the store server.** The mobile build permits no cleartext
   (Android `cleartextTrafficPermitted="false"`, iOS App Transport Security on), and the edge refuses
   a phone pairing code while the store's `store_lan_tls` is not `REQUIRED`, saying why. A store that
   issues phones therefore finishes its TLS rollout first.
6. **The MDM manages the device, it does not watch the person.** It is configured without location
   tracking, browsing, message or app-usage monitoring. Turning any of those on is not this record's
   decision: it needs a confirmed legal basis and notice to the employee first.

## What the release owner must build

1. The plugin's Kotlin (Keystore) and Swift (Keychain) files, the Rust trait and its desktop
   implementation, reviewed by an owner before any build reaches a phone.
2. `tauri android init` and `tauri ios init` in `apps/pos-station`, the mobile entry point and the
   `cfg(desktop)` gates (ADR-0304 decision 2), with cleartext off on both platforms and Android's
   network security configuration admitting user-installed roots for the store server only.
3. An Android build on an Ubuntu runner and an iOS build on a macOS runner with Xcode, in the
   release workflow (owner review, AGENTS.md §6).
4. The signing identities: an Android upload key and an Apple distribution certificate with its
   provisioning profile and Keychain access group, held as release secrets, never in the repository.
5. The organisation's Google Play Console bound to the MDM's Android Enterprise, and an Apple
   Developer Program organisation account with App Store Connect bound to Apple Business Manager.
6. The MDM policies of decision 4 for each store's phones, and the replay run on one real Android
   phone and one real iPhone before the first store gets phones.

The edge, cloud and console work of decisions 2, 3 and 5 is ordinary engineering in this repository,
in pull requests that cite this record.

## Owner items left open

- **Which MDM**, and its cost per phone (procurement).
- **Apple and Google organisation enrolment** (D-U-N-S number, legal entity names, who holds the
  accounts) (legal and procurement).
- **Employee data in the MDM.** The MDM holds which phone is assigned to whom: confirm the lawful
  basis and the notice under Decree 13/2023 for Vietnam (and the local rule in each other country),
  and, if the MDM vendor stores it outside the country, the cross-border transfer assessment.
- **Whether the default lifetimes suit service** (12 hours, 30 days): settings, changeable per
  scope without a release.

## Consequences accepted

- A phone away from the store's Wi-Fi longer than its token's lifetime needs a manager's code; a
  phone left unused past the outer limit always does.
- Stores that issue phones must be `REQUIRED` first, and phones must be enrolled before use: two
  operational steps before the first waiter gets one.
- The console's revoke reaches a store when it next pulls configuration (a wake, or within the
  poll); offline, the token's lifetime bounds the exposure and the till's revoke still works.
- `pos-proto` gains one additive heartbeat field and one config node; the edge gains one additive
  route. No event, money or permission change. The paired-device report carries no personal data.
