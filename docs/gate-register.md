# Gate register — everything only a human or real hardware can clear

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-11-24
**Relates to** [`go-live.md`](go-live.md) (the runbook these gates sit inside) · [`fork-checklist.md`](fork-checklist.md) (the values a fork supplies) · [`deploy-runbook.md`](deploy-runbook.md) (the deploy itself) · [`release-runbook.md`](release-runbook.md) (cutting a signed release) · [`roadmap-v3.md`](roadmap-v3.md) (slices A·P5 and B·W10, which are these gates) · [`capacity-and-reliability.md`](capacity-and-reliability.md) (what the model deliberately does not measure)

Most of this system enforces its own rules: the dependency rule is a test, the lints are `deny`, the
locale parity is a build step, ten `xtask` gates run on every pull request. This page is the
complement — **the things no amount of code can close**, because they need a person to decide, a
credential a machine must not hold, a physical device to be plugged in, or an outside body to
register something.

They are collected here for one reason: each of them is a **silent** blocker. Nothing goes red. CI
stays green, `main` stays green, the acceptance suite passes. The failure shows up later — at the
first release, at the first power cut, at the first tax audit — which is precisely the failure mode
this repository has spent a program fixing everywhere else.

**How to read a row.** *Kind* says who or what can clear it. *Blocks* is what stays broken until it
is cleared, stated as the symptom an operator would actually see. *Recorded in* is where the decision
lives once it is made — a gate whose answer is not written down is a gate that has to be cleared
again by the next person.

**The test a row must pass**, before it is added here: *is there a reason a script cannot do this?*
`bootstrap.sh` runs on the box on every deploy, invoked over SSH by `.github/workflows/deploy.yml`,
and already mints the database password, the broker token and the internal shared secret. So "someone
runs a command on the server" is **not** a gate — it is a line nobody has written yet. A real gate
needs one of: a secret a machine must not hold, a one-shot value only a person can take custody of, a
judgement no configuration can make, physical hardware, or an outside body.

The first version of this page failed that test three times, and §8 is where those rows went.

---

## 1. Human decision — before the first release

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| H1 | **Generate the minisign keypair**, on a trusted machine — not a runner, not the VPS ([D1](roadmap-v3.md)) | Every release. `release.yml` **fails before it builds** without `MINISIGN_SECRET_KEY`, because a release is never published unsigned | [`release-runbook.md`](release-runbook.md) · [ADR-0047](adr/0047-minisign-verification.md) |
| H2 | **Set `POS_EDGE_TRUSTED_KEYS`** (a repository *variable*, the second line of `minisign.pub`) | Every OTA install. It is a **build input and only a build input** — `pos-edge` exposes no runtime way to supply one, and a binary built without it refuses to install rather than trusting nothing | [ADR-0092](adr/0092-artifact-trust-chain.md) · `crates/pos-edge/src/trusted_keys.rs` |
| H3 | **Custody of the private half** — password manager or hardware key, offline, with a second key baked in where possible | Key rotation. Retiring a compromised key otherwise needs a release that the compromised key itself must sign | [`release-runbook.md`](release-runbook.md) · [ADR-0047](adr/0047-minisign-verification.md) |
| H17 | **Name two people who hold the release keys.** `MAINTAINERS.md` rule 1 requires two who can sign a release and reach the offline keys; its table has none. Naming maintainers is deferred by the owner (2026-10-14) | Signing a release when the one person who can is unavailable, and recovering from a lost key | [`MAINTAINERS.md`](../MAINTAINERS.md) · [`plans/standardisation.md`](plans/standardisation.md) |

H2 is the one most likely to be got wrong, because the *plausible* place to put a trust anchor is the
cloud's configuration tree, where it would be parsed, typed, and already in `EdgeSession`. A key
taken from there is a key an attacker who controls the cloud can choose, which turns the signature
check into a formality that verifies the attacker's artifact against the attacker's key. The shape
enforces it: `trusted_keys()` takes no arguments and the parser is private.

## 2. Human decision — before the first deploy

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| H4 | **A GitHub Environment named `production`, with a required reviewer** | The two-human property of the admin break-glass. Without a reviewer, `reset_admin` is a single-actor action that clears the super-admin and every session | [ADR-0045](adr/0045-first-boot-admin-enrolment.md) · [`fork-checklist.md`](fork-checklist.md) |
| H5 | **Branch protection + `CODEOWNERS` review routing** | Nothing at runtime — it gates the repository, and it is the reason a boundary change lands on someone accountable | [`engineering-guide.md`](engineering-guide.md) · `CODEOWNERS` |
| H16 | **Move the repository under a GitHub organisation, and create the `CODEOWNERS` teams.** A user-owned repository cannot have teams, and GitHub ignores a `CODEOWNERS` entry naming a team that does not exist, with no warning. So H5's routing does nothing today: not the owner review on `pos-core`, `pos-ports`, `pos-proto` and `.github/`, and not the routing of `tools/code-size-baseline.toml`. Deferred by the owner (2026-10-14) | Review routing and required owner review. Until then a size baseline grows only on a `size-baseline: grow` line that the ratchet checks and a reviewer reads | [`MAINTAINERS.md`](../MAINTAINERS.md) · `CODEOWNERS` · [`plans/standardisation.md`](plans/standardisation.md) |
| H6 | **The four VPS access secrets** (`VPS_HOST`, `VPS_USER`, `VPS_SSH_KEY`, `VPS_KNOWN_HOSTS`) | The deploy. `VPS_KNOWN_HOSTS` in particular: without it the deploy is trust-on-first-use | [`fork-checklist.md`](fork-checklist.md) §1 |
| H7 | **Choose the TLS posture** (`TLS_MODE`) — nothing is inferred from the hostname | Certificates, and transitively the event bus (§4). The wrong posture fails at bootstrap, by design, rather than silently downgrading | [ADR-0090](adr/0090-tls-postures.md) · [`fork-checklist.md`](fork-checklist.md) §4 |
| H8 | **Choose a hostname you own, before the first real store** | Nothing immediately — an `*.sslip.io` name works and gets a real certificate. But it is **bound to the IP**: change the VPS address and every store's `cloud_url` must be re-issued | [`fork-checklist.md`](fork-checklist.md) §4 |

## 3. Human decision — at first boot, and after

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| H9 | **Take custody of the first super-admin's TOTP secret.** The enrolment itself is one `curl`, and a script could make it; the `otpauth://` URI it returns is shown **once**, and a machine that keeps it has defeated the second factor | The console, and the break-glass path. The setup route then refuses further enrolments (`409`) — the token is spent, and recovery is `reset_admin` with a reviewer's approval | [`deploy-runbook.md`](deploy-runbook.md) §4 · [ADR-0045](adr/0045-first-boot-admin-enrolment.md) |
| H10 | **Choose an off-box backup destination** — which provider, which bucket, whose credentials | Off-box durability. A backup that lives only on the database's own box is not a backup. Only the *choice* is a gate: delivering the value to the box is [A2](#8-manual-today-and-should-not-be) | [ADR-0046](adr/0046-backups-and-restore.md) |
| H12 | **Where `NATS_PUBLIC=1`: restrict `4222` at the host firewall** wherever the stores' addresses are knowable. A cell that leaves the bus closed (the default, [ADR-0310](adr/0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md)) has nothing to restrict | Nothing functionally — which is the problem. Publishing the port makes the broker internet-facing with nothing in front of it but its TLS and its token. Stores on residential or mobile connections have no stable address, so no compose file can decide this | [ADR-0089](adr/0089-edge-event-bus-transport.md) · [`deploy-runbook.md`](deploy-runbook.md) §6 |

## 4. Human decision — per store

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| H14 | **If a store key is issued, give it both `read_config` and `relay_orders`** | Orders. With only `read_config` the store looks **healthy** — configuration syncs, the fleet view shows it alive — while the relay answers `403` on every poll and cloud-placed orders never reach the kitchen. The wizard pre-selects both; a hand-issued key can still get it wrong. A box with no store key syncs with its device credential, which carries both ([ADR-0143](adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)) | [`fork-checklist.md`](fork-checklist.md) §3 |
| H15 | **Install the `env` file as root, mode 0600** at `/etc/pos-edge/env` | Nothing visibly. It carries the store's sync key and the broker token in cleartext | [`fork-checklist.md`](fork-checklist.md) §3 · [ADR-0086](adr/0086-edge-keyvault-and-activation.md) |

## 5. Privacy and legal — before a real customer's data is processed

These are not deferrals. They gate the *first live store*, not a later country pack.

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| L1 | **Confirm the lawful basis** for processing under Vietnam's PDPD (Decree 13/2023) before the first live store, and record it | Nothing technical. The tooling deliberately does not decide this — fulfilment is a human obligation | [ADR-0076](adr/0076-subject-request-tooling.md) |
| L2 | **Confirm consent status, retention period, and a DPIA for customer analytics** | Analytics on customer data. `retention_days` is a value someone chooses, not a default to inherit | [ADR-0076](adr/0076-subject-request-tooling.md) · [ADR-0035](adr/0035-retention-and-pii-masking.md) |
| L3 | **Clear any cross-border transfer** — a DTA or explicit consent — before data leaves the country of collection | Any hosting region outside it. The hosting-region decision itself (APPI/DPDP) is B10.4 | [ADR-0076](adr/0076-subject-request-tooling.md) · [ADR-0114](adr/0114-region-is-required-recorded-visible.md) · [`roadmap-v3.md`](roadmap-v3.md) B10.4 |
| L3a | **Record the basis** for each store whose data rests outside its own country | A `differs` verdict on the store hub. The console warns and never blocks; the answer is a sentence a person writes, stored with both country codes and audited under `store.edge_placement.acknowledge`. The framework supplies the place to record it and decides nothing | [ADR-0114](adr/0114-region-is-required-recorded-visible.md) |
| L4 | **Name the Data Protection contact** an EU-resident rights request escalates to | Nothing technical. The tool hands over the payload; it never auto-fulfils | [ADR-0076](adr/0076-subject-request-tooling.md) |
| L5 | **Independent pentest**, after the security review — which now exists: [`security-review.md`](security-review.md), whose last section is the engagement's scope statement | Production sign-off | [`roadmap-v3.md`](roadmap-v3.md) B10.4, [`security-review.md`](security-review.md) §9 |
| L6 | **Legal and the DPO sign off L1 and L2 for Vietnamese stores** — the PDPD lawful basis, and the DPIA, retention period and consent — before the first live store. The owner decided on 2026-10-14 that the cloud for Vietnamese stores is hosted in Vietnam, so their data does not leave the country of collection; that settles where the data rests, not on what basis it is processed | The first live store in Vietnam | [`plans/standardisation.md`](plans/standardisation.md) · [ADR-0076](adr/0076-subject-request-tooling.md) |
| L7 | **Legal and the DPO sign off the wording of the drawer notice** a tenant confirms before its drawers are assigned to one person: `settings.item.shift.drawer_access.confirm` in `dashboard/src/i18n/en.json` and `vi.json`, the Vietnamese naming Decree 13/2023/NĐ-CP. The framework records who confirmed it and when; whether the sentence says what the law needs is theirs | The first live store that assigns its drawers (`DRAWER_ACCESS_ASSIGNED`) | [ADR-0169](adr/0169-a-setting-value-can-require-a-recorded-confirmation.md) decision 5 · [ADR-0167](adr/0167-a-till-has-its-own-cash-drawer.md) decision 9 |
| L8 | **Turn on full-disk encryption on every box that holds personal custom values.** A box that holds personal custom values runs with the operating system's full-disk encryption (BitLocker on the Windows reference box). The edge keeps them in its `subjects` table as plain JSON; only the store archive is sealed. The framework neither checks nor turns it on | The first store whose package declares a field `personal: true` | [ADR-0206](adr/0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) decision 10 · [`go-live.md`](go-live.md) step 21 |

## 6. Real hardware — cannot be cleared in CI

Every row here is something the deterministic model and the in-process suites explicitly do **not**
measure, and say so at the place they stop.

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| P1 | **Where `NATS_PUBLIC=1`: prove `4222` is reachable from outside the VPS.** Not a gate for a cell whose stores send events over HTTPS ([ADR-0310](adr/0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md)). `nats` sits on an `internal: true` Docker network; a published port is host→container DNAT, which *should* be unaffected — **this is recorded as unverified** | Every store's event publish, and transitively rollups, revenue, X/Z and reconciliation. A one-line fallback is recorded; report which one your deployment needed | [ADR-0089](adr/0089-edge-event-bus-transport.md) · [`deploy-runbook.md`](deploy-runbook.md) §6 |
| P2 | **Headless-Linux credential durability across a reboot, on real hardware.** Built ([ADR-0151](adr/0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md)): a vault key sealed with `systemd-creds` (TPM2 when present, host key otherwise), unsealed by root at each start, and the edge's secrets sealed under it in `/var/lib/pos-edge/vault`. Proven in a container against a real `systemd-creds` and real files; what a gate cannot do is **power-cycle a box with and without a TPM2** and see it come back activated | A headless Linux box surviving a power cycle without re-activation, proven on the boxes the fleet buys | [ADR-0086](adr/0086-edge-keyvault-and-activation.md) · [ADR-0151](adr/0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md) |
| P3 | **The Service Control Manager's own behaviour, and the WAL-on-Windows spike.** Narrower than it was: the wrapper is **built** (roadmap E4, `crates/pos-edge/src/service.rs`) and the `windows-2022` CI job compiles it, so a rename or a signature change fails a pull request. What no gate here can check is SCM itself — that a registered service reaches `RUNNING`, that a stop drains rather than kills, that a machine shutdown is treated as a stop, and that the documented failure action restarts the box when an install exits `1`. That needs a Windows machine with the service installed on it | Windows as a supported store target, and the Windows half of the release matrix | [`deploy/edge/README.md`](../deploy/edge/README.md) · [`roadmap-v3.md`](roadmap-v3.md) E4 · [`capacity-and-reliability.md`](capacity-and-reliability.md) |
| P4 | **OTA install → self-test → rollback on a real box.** Narrower than it was: the swap, the `.pre-update` copy, the boot marker, the attempt counter and the revert are ordinary filesystem operations and are now tested against a temporary directory (`crates/pos-edge/tests/ota_wiring.rs`). What a gate still cannot do is prove that **`systemd` restarts into the retargeted symlink and the store comes back trading**, and that the same holds for the 5–10 minute Windows swap | Trusting the rollout model on hardware. The simulator proves the *decision*, the wiring suite proves the *files*; neither can prove the restart | [ADR-0055](adr/0055-edge-ota-updater.md) Amendment 1 · `crates/pos-edge/src/installer.rs` |
| P5 | **Sudden power loss mid-transaction**, on the target machine | The recovery claim in the reliability matrix | [`capacity-and-reliability.md`](capacity-and-reliability.md) · [`roadmap-v3.md`](roadmap-v3.md) A·P5 |
| P6 | **Sustained soak at 222 events/s** against live PostgreSQL, for hours, without leaking | The throughput figure. The model deliberately does not measure it — NVMe `fsync` is the deciding factor and wall-clock time is the method | [`capacity-and-reliability.md`](capacity-and-reliability.md) |
| P7 | **Printer, KDS and card-terminal soak** on the pilot country's actual devices | The device matrix, and the card-terminal adapter | [`roadmap-v3.md`](roadmap-v3.md) A·P5, B10.3 |
| P8 | **What a real printer does with the bytes on a cable.** Much narrower than it was: a USB or serial `Transport` now exists ([ADR-0103](adr/0103-directly-attached-printers.md)) — `DeviceTransport` opens the device path and writes, and CI proves bytes arrive, that two jobs both land on one held handle, and that an absent device is `Unreachable` rather than a panic. What a temporary file cannot exercise is the **printer**: whether it renders what was sent, and whether the drawer on its kick port actually opens | The device matrix. A store can now be wired over USB; whether that store's model behaves is what a desk with hardware on it settles. The console field the drawer waited on exists now ([ADR-0165](adr/0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md)): CI proves the kick goes to the marked printer and to no other, and whether a real drawer springs is this gate | [ADR-0103](adr/0103-directly-attached-printers.md) · `crates/adapters/printer-escpos/src/device.rs` |
| P9 | **Whether the pilot's printers accept `GS v 0`, and at what width.** Much narrower than it was: the framework now draws any script it has a font for and sends it as a raster ([ADR-0102](adr/0102-printing-any-script.md)) — Vietnamese, Japanese, Chinese, Korean, Devanagari, Thai and Arabic, verified glyph-for-glyph, with the box reporting at boot which of them it can and cannot print. Two things stay hardware: that the store's actual model prints the raster command (universal in the standard, not yet checked on the pilot's units), and the **paper width** — the console says each printer's (ADR-0160), 576 dots for 80 mm and 384 for 58 mm, and a printer nobody has set is taken to be 80 mm; a raster wider than the head wraps and shears rather than clipping | The width, and the visual result on paper. A wrong width is a sheared ticket, which is why this is checked on a real head before a pilot rather than inferred | [ADR-0102](adr/0102-printing-any-script.md) · `crates/pos-render/examples/print-preview.rs` |
| P10 | **A printer reached through an agent on a real till.** The path is built and tested without hardware ([ADR-0112](adr/0112-print-agents.md)): a fake agent claims, acknowledges, loses an acknowledgement, sleeps past the claim lease and comes back with a wiped id, and CI runs all of it. Three things it cannot run. Whether `pos_print_agent` reaches the device node **as the service account the installers give it** — `LocalSystem` on Windows (`sc.exe create`), and an unprivileged `pos-agent` in the `lp` group on Linux, which covers `/dev/usb/lp0` and may not cover a `/dev/ttyUSB0` that most distributions put in `dialout`. Whether the claim → write → acknowledge loop holds over a real shop LAN against a printer that is slow, out of paper or jammed. And whether the five constants are the right ones: a 30-second claim lease, a 60-second silence gate and a 600-second job TTL are reasoned from service, and ADR-0112 records that **none has been observed in a real kitchen**. Nor has the 5 seconds a till waits for an agent to acknowledge a kick, `KICK_WAIT` ([ADR-0167](adr/0167-a-till-has-its-own-cash-drawer.md) decision 6): CI proves the kick reaches only the agent of the marked USB printer, and whether its drawer springs in time is this gate | Printing for any store whose edge is not in the shop — every `HOSTED_BY_OPERATOR` and `HOSTED_BY_PLATFORM` placement. ADR-0112 names `AGENT_SILENCE` as the one to watch: it gates every enqueue, so a value too low refuses printing on a healthy store while one too high queues jobs behind a dead agent | [ADR-0112](adr/0112-print-agents.md) · [`deploy/edge/pos-print-agent.service`](../deploy/edge/pos-print-agent.service) · [`deploy/edge/README.md`](../deploy/edge/README.md) |
| P11 | **That a headless Windows store produces a readable log, and that a code read out of it pairs a device.** The mechanism is built and unit-tested on Linux ([ADR-0117](adr/0117-a-headless-store-keeps-a-log.md)): the file opens, rotates, caps, refuses the pairing and auth targets, and survives a first sink that errors on every write — which is what a service's stdout handle does. What no gate here can run is the thing the record is about. Whether `POS_EDGE_LOG_FILE` and `POS_EDGE_PAIRING_FILE`, set as `REG_MULTI_SZ` on the service key, reach the process at all; whether `LocalSystem` can create `C:\ProgramData\pos-edge` and write in it; whether the installer's bounded wait is long enough on a shop-floor PC; and whether the URL the file holds actually redeems on a tablet. That needs a Windows machine with the service installed on it, and PowerShell cannot even be parsed on the `ubuntu-24.04` legs — the `build (windows-2022)` job is the only thing in CI that reads those scripts | **Windows as a pairable store target at all.** Until this is cleared, no Windows store can admit a device: the code is minted once per process start, the announcement goes to a discarded stdout, and no route mints a second one. This is the narrowest, highest-value hardware check in this section | [ADR-0117](adr/0117-a-headless-store-keeps-a-log.md) · [`deploy/edge/README.md`](../deploy/edge/README.md) · [`guides/bring-a-store-online.md`](guides/bring-a-store-online.md) |
| P12 | **The state directory's access control, on both platforms.** `C:\ProgramData\pos-edge` has **no explicit ACL** and `store.sqlite` sits in it under the inherited one, holding device token digests, staff sessions and subject rows permanently. ADR-0117 decision 9 declines to fix this with an `icacls` and says why: the state directory is a script *parameter*, so an elevated `icacls $Root /inheritance:r` with a wrong value is a destructive ACL-reset primitive, and `/inheritance:r` would leave SYSTEM and Administrators only — locking a standard-user till out of the log the installer's own text promises it can read. What is needed is a decision taken with a real machine's account layout in front of whoever takes it: which principal the service runs as, which reads the log, and which must never read the database. Pre-existing and larger than anything ADR-0117 introduced, which is why it is recorded rather than closed. **The owner decided on 2026-10-14** that a new ADR, superseding decision 9's deferral, settles the principals and the ACLs, and the installer applies them. [ADR-0174](adr/0174-a-windows-store-keeps-its-state-to-its-own-service.md) is that record. The Linux unit gives the state directory to its service alone, and the Windows installer runs the service as `NT SERVICE\pos-edge`, closes `data\` to every other account, reads the result back with `Get-Acl`, and keeps LocalSystem on any failure. That is checked against a fake Windows in `dashboard/scripts/installer-behaviour.ps1`, which proves the order of the steps and the fallbacks, never what Windows does with them. **Still open, and only a real Windows 10 or 11 PC can close it**, installed and then re-installed over a box on the old layout that was activated as LocalSystem: (1) a standard-user account signed in at the till uses the till, reads `logs\pos-edge.log`, and cannot open `data\store.sqlite`, `data\vault.key` or `data\pairing-url.txt`; (2) the first start as LocalSystem leaves Credential Manager empty, and the store is still activated after the switch to `NT SERVICE\pos-edge`; (3) `icacls` `/setowner` and `/reset` with `/L` leave `bin\current` a working link, and the `Get-Acl` check reads `OK` with no `FAIL` line; (4) the `secedit` grant leaves every other holder of `SeCreateSymbolicLinkPrivilege` in place, and an over-the-air update retargets `bin\current` under the virtual account; (5) the setup screen shows no state warning; (6) DPAPI, the sealed vault and the account survive a reboot. A domain whose group policy sets that user right can remove the grant, and the summary does not see it | Any claim that a store box's state is protected from a local user. It does not block bring-up | [ADR-0117](adr/0117-a-headless-store-keeps-a-log.md) decision 9 · [ADR-0091](adr/0091-durable-edge-auth-state.md) · [`security-review.md`](security-review.md) |
| P13 | **The kiosk cannot be left without a PIN** on the reference NUC, in phase 8's Windows kiosk mode: no desktop, window switch, developer tools, browser storage or address bar from a keyboard, a mouse or a touch gesture, and it comes back to the kiosk screen after a power cycle | Security review finding **K2**: a kiosk's device token otherwise leaves the box | [`real-hardware-gates.md`](real-hardware-gates.md) · [`security-review-overhaul.md`](security-review-overhaul.md) §3 |
| P14 | **10 ms on the reference NUC**: every act's tap to frame ready to paint at p95 ≤ 10 ms, with at least 100 samples and no long frame, in two runs, at the NUC's own speed (`ui/perf/gate.mjs`, `POS_PERF_CPU_THROTTLE=1`) | The owner's speed requirement on the pilot's machine, and ADR-0208 decision 4's calibration of CI's throttle | [`real-hardware-gates.md`](real-hardware-gates.md) · [ADR-0208](adr/0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md) |
| P15 | **10 ms on the pilot's tablet and phones**, by the same threshold per device class. It needs the till's tap telemetry (ADR-0197 decision 5), which is not built | The speed requirement on every device class the pilot uses | [`real-hardware-gates.md`](real-hardware-gates.md) · [ADR-0197](adr/0197-every-tap-paints-within-ten-milliseconds.md) |
| P16 | **Resource ceilings on the NUC** after eight hours of trading: edge memory under 300 MB, idle CPU under 5 % | Roadmap-v3 PF3 | [`real-hardware-gates.md`](real-hardware-gates.md) |
| P17 | **One edge at peak** on the NUC for an hour: 30 devices, 200 guest QR sessions and delivery intake, with PF1's p99 figures and no lost event. It needs a load driver, which is not written | Roadmap-v3 PF2 | [`real-hardware-gates.md`](real-hardware-gates.md) |
| P20 | **A card through a real terminal.** The edge's card route, the park on an unknown result and its three exits are built and tested against the fake and the port's contract suite ([ADR-0230](adr/0230-a-card-is-taken-through-the-terminal-port-and-an-unknown-result-parks-the-bill.md)). On the chosen vendor's terminal: a capture, a decline, a cable pulled mid-authorisation read as unknown and never as a decline, a look-up hours later, and a void of an unsettled attempt | Card payment at the pilot, and B10.3's adapter. The vendor is an open owner decision | [`metrics/devices-2026-11-phase-8-exit.md`](metrics/devices-2026-11-phase-8-exit.md) |
| P21 | **The till on the pilot's tablets and phones**, Android and iOS, in the browser today and in the Tauri mobile shell once it exists: the replay's flows by hand, and the device class each reports | ADR-0201 decision 4: a class is done when the till passes on a real device of it | [`metrics/devices-2026-11-phase-8-exit.md`](metrics/devices-2026-11-phase-8-exit.md) |
| P22 | **A weighed sale on a real scale**: the `Scale` port has a fake and a contract suite and no driver; the driver for the scale the owner buys, a settled and a moving reading, and a scale unplugged | Weighed items at a store with a scale (ADR-0223) | [`metrics/devices-2026-11-phase-8-exit.md`](metrics/devices-2026-11-phase-8-exit.md) |
| P23 | **The edge container on a real host**: `deploy/edge-image/` smoke-tested in CI; on a VPS, one store claimed, paired from a tablet over the host's reverse proxy, trading, stopped and started over the same volume with the outbox drained | A hosted placement (ADR-0110, ADR-0113); the host agent is not built | [`deploy/edge-image/README.md`](../deploy/edge-image/README.md) |

## 7. External registration — a third party must act

| # | Gate | Blocks | Recorded in |
|---|---|---|---|
| X1 | **Japan qualified-invoice registration number** | The JP receipt block, and therefore JP go-live | [`roadmap-v3.md`](roadmap-v3.md) B10.1 |
| X2 | **India GSP / IRP sandbox registration** | The e-invoice adapter (IRN + signed QR), and therefore IN go-live | [`roadmap-v3.md`](roadmap-v3.md) B10.2 |
| X3 | **Hosting-region decision** under APPI / DPDP | Where the cloud may run for those countries. Pairs with L3 | [`roadmap-v3.md`](roadmap-v3.md) B10.4 |

---

## 8. Manual today, and should not be

**These are not gates.** They are lines nobody has written, and they are here so the distinction is
visible rather than lost. Each is a backlog item with a home.

A gate is cleared once and stays cleared. An entry below is *work* — and while it sits undone, every
deployment pays for it again, which is the cost that makes it worth naming.

| # | What is manual now | Why it does not need a person | Where it lands |
|---|---|---|---|
| A2 | **Delivering `RCLONE_REMOTE` to the box** | `.github/workflows/deploy.yml` already pipes `DOMAIN`, `TLS_MODE`, `ACME_EMAIL` and `CF_DNS_API_TOKEN` down the same SSH line. One more variable is one more line. *Choosing* the destination stays [H10](#3-human-decision--at-first-boot-and-after) | `deploy.yml` + [`fork-checklist.md`](fork-checklist.md) §2, whose "no workflow reads it" note describes the gap and should say so |
| A3 | **Installing the certificate-export cron line** | `bootstrap.sh` already runs `tls-export.sh` once on each deploy. Writing the crontab entry is one more command in the same script — and doing it there also closes the hole where a stopped exporter is invisible until a certificate expires weeks later | `bootstrap.sh`, beside the existing `tls-export.sh` call |
| A4 | **Counting the clicks a console flow actually takes** | `ui/` is done: the `replay` CI job drives a browser over `examples/minimal-edge` and walks every declared selling flow, so a tap nobody declared now fails a pull request ([ADR-0109](adr/0109-counting-the-taps-an-operator-makes.md)). The console half is not, and deliberately: `dashboard/scripts/step-budget.mjs` carries `budget: null` on every task because a till's two-and-three-tap ceiling is not a back office's, and there is no ceiling yet for a browser to defend. So this row is now waiting on **a decided number**, not on a harness — the harness exists and is one config away | `dashboard/` CI job, alongside its analyser · [`ui-ux.md`](ui-ux.md) §1.6 |

**A5 is closed.** *Verifying `ui/`'s pure TypeScript by reading it* was the last row here. `ui/` now
runs the console's Vitest, at the console's version, on every `pnpm build` (so in the `ui` CI job),
with first tests for the three modules the row named: `api/edgeVersion.ts`'s three "do not warn"
rules, `api/credentials.ts`'s token-goes-base-stays asymmetry, and `state/cash-count.ts`
(`ui/unit/`). The row's other half was already stale: `dashboard/` has run Vitest since #258.

**A1 is closed.** *Minting the Garage S3 access keys* was the third row here. `bootstrap.sh` now
creates the layout, the bucket and the key and writes them into `secrets/cloud.toml`, idempotently,
on every deploy (#177) — so nobody SSHes into the box for it. Kept as a line rather than deleted
silently: the owner's question ("why is so much of a deploy manual?") is what produced this whole
section, and a row disappearing without a note would lose the answer.

## How this page got it wrong the first time

All three rows above were published as human gates, and an owner caught it with one question: *why so
many manual steps?*

The error was mechanical. Each row cited a document that describes the step as something an operator
does — the deploy runbook says "add the cron line", the fork checklist says `RCLONE_REMOTE` "lives on
the box" — and all of those are accurate descriptions of **today**. Turning "this is currently done by
hand" into "this requires a hand" is the inference that does not follow, and citing a source does not
protect against it: the sources were right, the conclusion drawn from them was not.

Which is why the test is now stated at the top, before the tables. It is one question, and it would
have caught all three.

---

## Keeping this page honest

Every row above cites a file that already made the claim. Nothing here is a new requirement invented
by this page, and that is deliberate: a register that *adds* obligations becomes a second source of
truth and drifts from the first. When a gate is cleared, record the answer where the *Recorded in*
column points, and mark it here — this page tracks whether a gate is open, not what the answer was.

When a gate stops needing a human, delete the row. **P1** disappears the day someone runs `nc -zv`
against a real box and writes down the result. That has already happened twice: **H11** (add the
certificate-export cron line) and **H13** (mint the Garage S3 access keys on the box) were published
here as human gates, moved to §8 when the owner asked why so much of a deploy is manual, and H13's
successor **A1** then closed outright — `bootstrap.sh` creates the layout, the bucket and the key
itself. A register that only grows is one nobody reads.

**The numbers are not reused, and the sequence therefore has gaps** — there is no H11 or H13 today.
Renumbering would silently redirect every link and every note that cites a gate by number, including
the ones in `deploy-runbook.md` and this page's own §8. A gap means a row was removed; the history is
in git, and the reason is usually recorded in §8.
