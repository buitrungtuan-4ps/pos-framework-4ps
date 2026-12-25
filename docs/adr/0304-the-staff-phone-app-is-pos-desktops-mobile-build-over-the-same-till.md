# ADR-0304 — The staff phone app is POS Desktop's mobile build, over the same till

**Status** Accepted 2026-12-24; superseded in part by [ADR-0311](0311-a-staff-phone-keeps-a-short-lived-token-in-the-os-key-store-and-is-issued-through-mdm.md) (decision 4's token store, decision 6's cleartext) · under the owner's request for a staff ordering app on Tauri v2 with
the till's full business ("app mobile đặt món cho nhân viên với đầy đủ nghiệp vụ tương đương bản POS",
"sử dụng Tauri v2"); where the token rests stays
[ADR-0231](0231-a-phone-keeps-its-till-token-in-a-store-the-owner-chooses.md)'s owner choice ·
**Owner** @maintainers-architecture · **Date** 2026-12-24 · Extends
[ADR-0201](0201-the-till-runs-on-every-device-class.md) decision 1 · Relates to
[ADR-0001](0001-offline-first-store-autonomy.md),
[ADR-0111](0111-a-second-origin-may-address-the-edge.md),
[ADR-0147](0147-pos-station-is-a-tauri-shell-over-the-edge.md),
[ADR-0196](0196-every-act-paints-first-and-money-waits-for-the-edge.md),
[ADR-0281](0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)

## Context

The owner asks for a mobile app with which waiters take orders, with the same business as the till,
built on Tauri v2 so that more platforms can follow. What exists on 2026-12-24 (`f5b74899`):

- **POS Desktop** (`apps/pos-station`) is already Tauri v2 (`tauri` 2.11.6 in its lock). It is a
  `main.rs` binary with desktop bundles only (`deb`, `nsis`); it has **no Android or iOS target**,
  no library entry point, and its tray, print-agent sidecar, kiosk and `keyring` store are
  desktop-only.
- **ADR-0201 decision 1** already says Android and iOS are mobile builds of this app in Terminal
  mode; **ADR-0231** (Proposed) lists four places a phone could keep its till token.
- **The till already has a phone class** (`docs/ui-ux.md` §1 principle 9): phone is the base layout,
  and the replay checks every route at 390×844 for sideways overflow and 48 px targets.
- **This environment cannot build a mobile app**: the Android SDK and NDK come from a host the
  egress proxy refuses, and iOS needs macOS (`spike/tauri-mobile-feasibility`).

## Options considered

1. **A separate staff app with its own UI** (React Native, Flutter, or a second web app). A second
   copy of every order, modifier, combo, split and void rule to keep in step with each edge version;
   ADR-0147 rejected exactly this for the desktop.
2. **The till in the phone's browser, installed to the home screen.** Works today with no build, but
   nothing keeps the token outside browser storage, nothing holds the screen awake, and it is
   ADR-0201's stated fallback, not its decision.
3. **POS Desktop's own mobile build, loading the till its store server serves** (chosen). One app
   on desktop, Android and iOS; one UI, the edge's.

## Decision

1. **The staff phone app is POS Desktop built for Android and iOS.** One crate, one
   `tauri.conf.json` with platform overrides, one identifier family. Its window loads the till from
   the store server's own URL, as on desktop, so the phone always runs the till version its edge
   serves and no second UI codebase exists. "Staff app" is a role of that build, not a product.
2. **Terminal mode only, the till only.** On a phone the shell is a library with a
   `#[cfg_attr(mobile, tauri::mobile_entry_point)]` entry point; the tray, the print-agent sidecar,
   kiosk mode and the desktop `keyring` store are compiled only under `cfg(desktop)`. A phone
   prints through the store server's printers, never its own.
3. **Business parity is the till's phone class, measured.** Every act a waiter's role holds by
   default (`Role::Server`'s permissions in `pos-core::permission`) must be reachable and usable at
   390×844: the floor, opening and seating a table, order entry with choices and combos, sending to
   the kitchen, transfer, the check, split and merge, discount within the role's ceiling, payment
   (card through the store's terminal, a QR tender), and a void that asks a supervisor's code and PIN.
   The replay asserts it at that size. Acts that need a till's own hardware — the cash drawer, the
   shift count, paid in and out, a scale — stay on a till; the phone shows the till's existing
   sentence for a device that is not a till (`shift.not_a_till`), never a hidden button.
4. **Pairing is the till's, the token's rest is ADR-0231's.** The phone pairs with a manager's
   six-digit code like any till ([ADR-0030](0030-pairing-and-offline-auth.md)); its role and permissions come from the person who signs
   in, not from the device. Until the owner accepts an option of ADR-0231, no mobile build is handed
   to staff; a build for a pilot on store-owned, managed phones may use ADR-0231 option 1 only if the
   owner chooses it as that stopgap.
5. **Offline is ADR-0001's, on the store LAN.** The phone needs the store's Wi-Fi, never the
   internet: a cloud outage changes nothing for it. When the phone loses the store server, the till
   behaves as it does on any device (ADR-0196): the act rolls back and reads again, payment waits,
   nothing is queued on the phone and nothing is sent twice. A waiter walks to a till, or back into
   coverage.
6. **The LAN connection follows ADR-0281.** The Android build trusts the user-installed store root
   (its network security configuration admits user certificates) so that "Trust this store" works
   as on any Android browser; iOS uses the configuration profile ADR-0281 already describes. While a
   store's `store_lan_tls` is `OFF` or `OFFERED` the build permits cleartext to the store server, as
   the browser does today; stores that give phones to staff are advised to move to `REQUIRED`.
7. **Builds and signing are the release owner's.** An Android debug build runs on an Ubuntu runner
   with its preinstalled SDK and NDK; iOS needs a macOS runner and an Apple signing identity. No
   workflow, signing key or store account is added by the pull requests that implement this record;
   adding them is a release-owner change with an owner review (AGENTS.md §6, §8).

## Consequences accepted

- **No second UI.** Phone layout bugs are fixed in `ui/`, once, for the browser, the tablet and the
  app alike; the cost is that the till's phone class must stay a first-class layout, which the
  replay at 390×844 enforces.
- **The app gains a library target and `cfg(desktop)` gates**, with no new dependency; the mobile
  token store, when chosen, is a dependency or native code behind its own review (ADR-0231).
- **The phone is useless without the store's Wi-Fi.** That is the same as a till without the store
  server, and the price of the edge being the only writer.
- **Cleartext on the LAN during rollout** is accepted for the phone exactly as for the browser; it
  ends store by store with `REQUIRED`.
- **WebView differences** (Android System WebView, WKWebView) are proven only by running the replay
  on a real device of each kind, which needs hardware this environment does not have.
- **Data:** nothing personal is added; the device token is neither personal nor card data
  (ADR-0231), and the phone writes no PII outside the edge's existing routes.
