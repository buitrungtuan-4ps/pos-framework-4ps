# Bring a store online

**Status** Accepted · **Owner** @maintainers-cloud · **Last reviewed** 2026-08-25

Everything from an empty store machine to a till taking money, driven from the cloud dashboard — no
ULID typed, no command run on the server. This is the store-tier counterpart to
[Start from zero](start-from-zero.md), which brings up the cloud; do that first.

## Before you start

- The **cloud is deployed** and you are signed in as super-admin (Start from zero, Part 2).
- A **store machine** — a mini-PC in the shop, Windows or Linux — with the `pos_edge` binary on it.
- The machine and its devices (till, printer, KDS) share one LAN.

The five steps are in the order they have to happen: **create · install · activate · publish · sell.**
Each one is a precondition of the next, and none of them can be skipped or reordered — an
unactivated box serves nothing but `/setup`, and a box with no published configuration has no staff
roster to sign anyone in against. [`docs/go-live.md`](../go-live.md) is the same sequence for a whole
estate.

## The mental model — two tiers, three artefacts

The [two tiers](README.md#the-one-thing-to-understand-first-there-are-two-tiers) split cleanly: the
cloud is the back office, the store machine makes the money and never stops when the internet does.
Provisioning is the act of telling each side about the other. It produces **three artefacts**, and it
matters which is which:

| Artefact | What it is | Where it lives | Secret? |
|---|---|---|---|
| **`config.toml`** | Names *which store* this machine is (`store_id`), *which cloud* it dials (`cloud_url`), and *which event stream* it publishes into (`[nats]`) | On the store machine, on disk | No — a store id, a cloud URL and a stream name are all public facts ([ADR-0004](../adr/0004-cloud-owned-configuration.md)) |
| **`env`** | The store's scoped sync key, and the event-bus URL when there is one | `/etc/pos-edge/env`, root-owned, mode 0600 | **Yes** — this is the file that holds a credential |
| **Activation code** | A one-time `XXXX-XXXX-XXXX` the **store server** trades for its cloud credential — one per box, not one per till | Typed once at `/setup`, then spent | Treat as one — it *is* the credential until spent ([ADR-0050](../adr/0050-activation-code-exchange.md)) |
| **API key** (optional) | A token for the public `/v1` API | Your integration's secret store | Yes — shown once, never recoverable ([ADR-0037](../adr/0037-api-keys.md)) |

The box's credential is never in either file: it is minted by activation and kept in the machine's OS
keyring ([ADR-0051](../adr/0051-device-credential-provisioning.md)). That separation is deliberate — a
leaked `config.toml` cannot sell, and a machine swap re-activates without re-editing anything. The
**store**'s sync key is different: it authenticates the box itself to `/sync`, so it lives in the
keyring where possible and in the mode-0600 `env` file otherwise.

The tills are a **third** thing, and the one most often confused with activation. A tablet does not
activate; it **pairs**, with a six-digit code the store server itself mints and holds in memory for
five minutes ([ADR-0030](../adr/0030-pairing-and-offline-auth.md)). Activation is the box telling the
cloud who it is; pairing is the box telling a tablet it may talk to it. They involve different codes,
different lifetimes and different sides of the wire, and the steps below do them in that order.

---

## Step 1 — Create the store in the dashboard

Pick the tenant in the top bar, then open the **Stores** screen and choose **Guided new store**
(`/stores/new`). HQ's wizard asks for the store's name, brand and country; the API key and the setup
files are on **For the technician** (`/stores/technician`, *Dành cho kỹ thuật viên*), which the
wizard links at its end for the store it created (UX Phase 2). In order:

1. **Details** — name the store (e.g. *Bến Thành*), optionally put it under a brand, and choose its
   country, and optionally start from the country's **starter**, where its pack has one, or another store's setup (tax
   classes and rates, reason codes, kitchen stations, floor; never staff, devices or credentials,
   and nothing applied until HQ applies it). The country is what the wizard's link to the **Store profile and language** group in **Settings** carries: there it fills the country's
   currency, timezone and rounding into the form, for HQ to review and apply. It is created
   in the registry ([ADR-0065](../adr/0065-cloud-org-registry.md)); the ULID is assigned for you.
   As it creates the store, the cloud gives it the owner's **new-store values** — the *New store*
   column of [`configuration.md`](../configuration.md): among them refusing to sell while no shift
   is open, and checking each person's own permissions
   ([ADR-0160](../adr/0160-everything-a-store-runs-differently-is-published-configuration.md),
   [ADR-0266](../adr/0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md)).
   `POST /admin/stores` does this on every path, so a store a script or a partner creates starts
   the same way; its answer lists the values in `new_store_values`, and the wizard shows them.
   If that fails, the store is still created and the wizard says so, with a link to **Shared
   settings** for the store, which gives the values again or publishes the store again.
   Some new-store values come from the store's **country pack** rather than the register — in
   Vietnam, asking a reason of a drawer that closes more than 20,000 ₫ over or short ([ADR-0183](../adr/0183-a-country-pack-seeds-a-new-stores-settings.md)).
   The wizard runs before the store has a country, so those arrive when the store's locale naming
   its country is applied, whichever way: from its draft in the Settings area's **Store profile and
   language** group, or from the pending-changes bar. Each one no scope
   sets is saved at the store's own scope and the store's settings are then published once; one
   the tenant, a brand, a group or the store already sets is kept, and the console says which. A
   store still missing one — the fill was refused, or the pack gained a setting after the store had
   its country — is offered it in that group: "1 country default not set", with **Fill**.
2. **API key** (on *For the technician*) — **optional**, and **Skip the key** is the usual choice. A box activated with a code
   (Step 3) syncs, relays orders and publishes events with the credential activation gives it
   ([ADR-0143](../adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)), so it
   needs no store key. Issue one for a box you set up by hand with `-SyncKey`. It is issued **bound
   to the store you just created**, which is what the `/sync/stores/{id}/…` routes require: those
   serve one store its own configuration, employee roster included, so a key naming another store —
   or naming none — is refused there. `read_config` and `relay_orders` are pre-selected together and
   you should keep both: with only `read_config` the box syncs its configuration and looks healthy
   while the order relay answers `403` on every poll, so orders placed in the cloud never reach the
   kitchen. The key is shown **once**, above the files that already embed it.

   Issuing a store key by hand instead (**API keys** screen) works the same way, but you must pick
   the store in *Which store is this key for?*. A tenant-wide key is right for an integration that
   reads a whole tenant's rollups and wrong for a box: the box will authenticate and then be refused
   on every sync call.
3. **Handoff** (on *For the technician*) — the page produces the two files the box needs, and an installer that contains
   both. Set the listen port here if this machine cannot use the default `8787`, then download what
   the next step calls for:
   - **`config.toml`** — `store_id`, `cloud_url`, `bind` if you changed the port, and the `[nats]`
     stream and subject the store publishes its committed events into. Those last two are the
     **fleet's**, not this store's, and they match the `[nats]` section of `cloud.toml` on the cloud
     box — one stream, one subject, the same on every store ([ADR-0087](../adr/0087-edge-relay-and-event-publish.md)
     Amendment 1). Leave them alone unless you have changed the cloud's side too.
   - **`env`** — the sync key, plus a commented `POS_EDGE_NATS_URL`. Fill that line in only if the fleet
     uses NATS and the cloud's event bus is open (`NATS_PUBLIC=1`,
     [ADR-0310](../adr/0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md)); otherwise the
     store sends its events over HTTPS and the line stays commented: `tls://:<token>@<your cloud host>:4222`, with the token from
     `deploy/secrets/nats.conf` on the VPS ([ADR-0089](../adr/0089-edge-event-bus-transport.md), and
     the *store event bus* section of the [deploy runbook](../deploy-runbook.md)). Without it the
     store still sells and still keeps every event durably in its outbox — but the cloud receives
     nothing, so rollups and reports read empty.
   - **`install-pos-edge.sh`** — a Linux installer for *this* store, carrying both files above
     inside it. Prefer it; Step 2 says why. It therefore **contains the store's key**: treat it as a
     password and delete it once the box is up.
   - **`install-pos-edge.ps1`** — the same for a Windows till, carrying `config.toml` inside it and
     putting the key on the service's own registry key (Windows has no `env` file). Same warning:
     it contains the store's key.

   **Open the console at its `https` address for this step.** Every file names the address you are
   looking at as the store's cloud, and a store dials its cloud over `https` only, loopback
   included. A console opened over plain http therefore offers none of the files, and says why: a
   `config.toml` with an `http` `cloud_url` installs a box that refuses its cloud, logs one error
   and runs LAN-only with no staff and no menu. The **Move to a new box** drawer
   ([Replacing the machine](#replacing-the-machine)) follows the same rule.

> `config.toml` carries no secret, so it can sit beside the binary with ordinary permissions. `env`
> carries the one secret and must be installed root-owned and mode 0600. Do not merge them, and do not
> put the key in `config.toml` — the edge would load it, but the file is not protected like the other
> one, and a support screenshot of a config file should never leak a credential.
>
> The commented `advertised_ip` and `store_path` lines are optional overrides; leave them commented
> unless you have a reason. `tenant_id` is not a key the edge accepts — the store id is enough.
>
> The archive interval is the store's recovery point: the box snapshots its whole database every so
> many hours, seals it on the machine, and ships only ciphertext to the cloud
> ([ADR-0124](../adr/0124-a-store-that-can-be-restored.md)). It is a setting now,
> `backup.interval_hours` in the console's shared settings, a day unless someone sets it; lower it
> for a busy shop and the recovery point shortens. The file's `backup_interval_hours` is deprecated
> as a number, and `backup_interval_hours = 0` is the one thing it still does that the console
> cannot: the store ships nothing, which the log says loudly at every start-up. Archiving needs
> `cloud_url`, the scoped sync key, and a cloud configured for it; a box missing any of those trades
> normally and names the missing piece in its log. A cloud without archive storage answers every
> round without a key. The box says once per start, at INFO, that the cloud keeps no store archives,
> and keeps asking each interval, so archives start once the cloud is configured for them
> ([ADR-0185](../adr/0185-the-cloud-says-when-it-keeps-no-archives.md)). A cloud it cannot reach is
> still a warning every round. The store's sync is not affected.

## Step 2 — Install the store server and drop the config

`pos_edge` runs as an operating-system service so it starts on boot and restarts on crash. On both
Linux and Windows, let the wizard's installer do it; go by hand only on a host you manage some other
way.

### The installer (Linux, recommended)

On **Ubuntu 24.04** or newer. Copy the `pos-edge` binary of the release and the downloaded
`install-pos-edge.sh` onto the machine, then:

```
sudo sh install-pos-edge.sh ./pos-edge
```

On an older system, Debian 12 included, the released binary does not start (it needs glibc 2.39), and the
installer says so and changes nothing.

It creates the `pos` service account, lays out the update slots, writes both files with the right
owners and modes, installs and enables the unit, and prints the status. Read it first if you like —
every line is plain `sh`, and the only thing it fetches is the font that Vietnamese receipts need, where the
machine has none. Running it again is safe: it
refreshes the config, the unit and the rescue copy, and deliberately **leaves an already-installed
binary alone** so a box that has updated itself over the air is not quietly rolled back to whatever
binary you happened to be holding.

Then **delete the script** — it carries the store's key.

### The installer (Windows, recommended)

Copy the `pos_edge` binary and the downloaded `install-pos-edge.ps1` onto the machine, then, in a
PowerShell started as an administrator:

```
powershell -ExecutionPolicy Bypass -File .\install-pos-edge.ps1 -Binary .\pos-edge.exe
```

It lays out the same update slots, writes `config.toml` with an **absolute** database path, registers
the service on `bin\current`, puts the store key on the service's own registry key rather than in a
machine-wide variable, and sets the failure actions that are what bring the box back after an
over-the-air update. Running it again is safe, and it leaves an already-installed binary alone for
the same reason the Linux one does.

Then **delete the script** — it carries the store's key.

If you have no wizard-generated copy — a store the console did not create — use
[`deploy/edge/install-pos-edge.ps1`](../../deploy/edge/install-pos-edge.ps1), which is the same
script taking the store's values as parameters.

### One file, double-clicked (Windows)

The binary carries that same script ([ADR-0140](../adr/0140-a-store-pc-installs-itself-from-one-file.md)).
The console hands it out already named for its store and cloud
([ADR-0141](../adr/0141-the-console-hands-out-the-installer-by-name.md)): the Stores screen's **Move
to a new box** drawer and the last step of the new-store wizard both offer **Download the setup
file**. It starts from the version the store's rollout targets, or you type the version your stores
run. The link appears once the cloud holds a Windows build of that version; if it does not, fetch the
release on the OTA screen first. The file is the release's own `pos-edge.exe`, byte for byte, named

```
pos-edge-setup_<cloud host>_<store ULID>.exe        e.g. pos-edge-setup_pos.example.vn_01J9ZQ3M6V4Q1ZB2Y7H8K5N0PX.exe
pos-edge-setup_<cloud host>@<port>_<store ULID>.exe for a cloud on a port other than 443
```

— which is also how to name a release binary by hand when there is no console to hand. Copy it onto
the machine and double-click it. It asks for administrator rights (the UAC prompt), runs the script
with those values in a window that stays open, and opens this box's **`/setup`** page when the service
is up, for Step 3. Or, from an administrator prompt with any file name:
`pos-edge.exe install --store <ULID> --cloud https://<cloud host>`.

**The activation code is the only secret you handle.** The credential it mints authenticates the
box's config sync, heartbeat, order relay and event publishing, for this store only
([ADR-0143](../adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)), so there is no
store key to paste and no broker token to copy. A store key still works if you give the box one
(`-SyncKey`, or the script's `-AskSyncKey` prompt when you run it yourself), and then the `/sync`
loops use it instead. The console will not offer the file when it was opened over plain http, because
the file tells the store to dial the cloud over `https`, the only way a store dials it. Windows
SmartScreen warns on the file unless your fork signs it
([ADR-0142](../adr/0142-windows-signing-is-the-forks-choice.md)): the browser may ask whether to keep
the file (keep it), and Windows opens with **Windows protected your PC** (choose **More info**, then
**Run anyway**). It happens once per PC, at that first double-click; updates install without it, and
the console's setup-file panel says the same.

### A box with no store yet: claim it

A box can also be installed **without** a store, from one image for every store
([ADR-0148](../adr/0148-an-unclaimed-box-shows-a-code-and-the-console-claims-it.md)). It has no
`config.toml`, so on first boot it runs `pos-edge claim --cloud https://<cloud host>` instead of
serving:

1. The box shows an eight-character code, `XXXX-XXXX`, in its log and on a page at
   `http://127.0.0.1:8080/` that its own screen can show. The page is the code and nothing else:
   there is no store yet, so there is no till around it.
2. In the console, open **Activation → Claim a box**, type the code (case and dashes do not matter)
   and choose the device this box becomes. You need `console.devices.manage`.
3. Within a few seconds the box collects its device credential, keeps it in the keyring, writes
   `config.toml` for that store and exits. Start the store server; that credential is all it needs to
   sync, so Step 3 below is already done.

A code lasts an hour and works once; an unused code is replaced by a new one on the box. Run the claim
**as the service's own user**, because the keyring is per user on Linux: a credential kept by `root`
is one a service running as `pos` never finds.

### By hand (a host you manage yourself)

The step-by-step for both platforms is in
**[`deploy/edge/README.md`](../../deploy/edge/README.md)**. Put the downloaded `config.toml` where
`POS_EDGE_CONFIG` points (the systemd unit uses `/var/lib/pos-edge/config.toml`; the Windows example
uses `C:\pos\config.toml`), then install the `env` file with restricted permissions:

```
sudo install -o root -g root -m 0600 env /etc/pos-edge/env
```

The service unit reads it through `EnvironmentFile=-/etc/pos-edge/env` — the leading `-` means a
missing file is not an error, so a LAN-only demo box needs no env file at all. Then start the service.

**On Windows there is no `env` file** and the command above is POSIX-only. The two values it carries
— `POS_EDGE_SYNC_KEY` and `POS_EDGE_NATS_URL` — go on the service's own registry key instead (which
is what the installer above does for you);
[`deploy/edge/README.md`](../../deploy/edge/README.md) has the exact `reg add` line and why
service-scoped beats machine-wide. The sync key's proper home on either OS is the credential store,
and the environment variable is a headless bring-up override.

One thing the manual path gets wrong more often than any other: since
[ADR-0055](../adr/0055-edge-ota-updater.md) Amendment 1 the unit starts
`/var/lib/pos-edge/bin/current`, a symlink the edge retargets to install its own updates. A box with
the binary only at `/usr/local/bin/pos-edge` trades perfectly well and silently never self-updates.
`deploy/edge/README.md` has the layout; the installer above exists because typing it is easy to get
wrong.

Either way, the machine now knows which store it is, opens its SQLite event log, and serves the store
UI on the LAN (`0.0.0.0:8787` by default).

### The listen port, which on Windows is not open by default

**The installers open it for you** — this used to be a step here, and the failure it causes is the
most misleading one in the whole bring-up, so it moved into the script.

Defender Firewall drops an inbound connection to a port no rule names, silently and with no log line
on either side. A Windows store installed correctly in every other respect therefore comes up, opens
its database and writes its pairing URL, while every till on the floor gets a connection timeout —
which looks exactly like a broken install. The Windows installer adds one rule, `pos-edge (TCP
8787)`, on the **Private** profile only: the port is plain HTTP on the shop LAN, so a Public-profile
rule would offer the till API to whatever network the box is plugged into next. Domain is left alone
deliberately, for an estate that manages this with group policy. Re-running with a different port
moves the rule rather than leaving the old port open beside the new one.

On Linux there is usually nothing to do — a stock Debian or Ubuntu box ships no active packet filter
— so the installer acts only on a filter that is actually **running** (`ufw status` reporting active,
or `firewall-cmd --state` succeeding). A blind `ufw allow` on a box where ufw is installed but
inactive would silently record a rule that first takes effect the day somebody enables the firewall
for an unrelated reason, which is a change to the store's exposure made months earlier by an
installer nobody remembers running.

If the rule could not be added — a firewall switched off, driven by policy, or a Windows build
without the `NetSecurity` module — the installer says so and carries on: the service is registered
and running either way, and it is the port, not the store, that needs attention. Verify from a
second machine on the LAN with `curl http://<the box>:8787/` before you go looking for anything else.

None of this is a perimeter rule. **The store still accepts no inbound connection from the cloud**
and needs no port forward on the router: every cloud→store flow is a store-initiated pull
([ADR-0001](../adr/0001-offline-first-store-autonomy.md),
[ADR-0061](../adr/0061-order-relay.md)). What is being opened is one host firewall, to the tills and
kitchen displays on the same LAN.

### Reading the boot log

**Do this now, before Step 3.** Everything the store server has to say — a config it will not parse, a
missing font, a refused sync, and the pairing URL Step 5 needs — is in its log, and each of the
remaining steps sends you back here when it does not behave.

* **Linux** — `journalctl -u pos-edge -n 50`. `systemd` captures the process's output by default; the
  unit configures no log file, and needs none.
* **Windows** — `Get-Content C:\ProgramData\pos-edge\pos-edge.log -Tail 50`. A service started by the
  Service Control Manager has **no console**, so that output goes nowhere unless the server is pointed
  at a file — which is what the installer's `POS_EDGE_LOG_FILE` does
  ([ADR-0117](../adr/0117-a-headless-store-keeps-a-log.md)). The file is rewritten at every start-up,
  keeping the previous run beside it as `pos-edge.log.1`, and it is capped so it cannot fill the disk
  `store.sqlite` lives on. `-Tail 50` rather than Notepad: it is the bounded read `journalctl -n 50`
  is, and `tracing` writes LF-only lines that older Notepad renders as one.

The line to look for is `pos_edge listening`. If it is not there, nothing after it happened either.

A part of a till's screen that failed to draw shows as `a till region showed its error state`, with
the region's `component_id`, the till's `ui_version` and `device_class`, and an `error_count`: at
most one line a minute for each, and never which device or person
([ADR-0335](../adr/0335-the-till-reports-a-regions-error-state-to-its-edge-log-in-closed-fields.md)).
A minute with more than 32 of them adds one `till region errors past the key limit` line.

## Step 3 — Activate the store

Activation is what gives the box its cloud identity, and it is **ahead of pairing and ahead of
selling**: until it is done the store serves nothing but `/setup`, and no cloud loop runs
([ADR-0086](../adr/0086-edge-keyvault-and-activation.md)).

1. In the dashboard, **Activation** (with the store in context): pick the device by name, or **Add a
   device** (name + kind — POS terminal, printer, kitchen display, tablet). It is created in the
   registry — no ULID typed.
2. **Issue a code.** A `XXXX-XXXX-XXXX` activation code appears **once**. A cloud that names its
   cell prints it with the cell's id in front, `VN1-XXXX-XXXX-XXXX`
   ([ADR-0181](../adr/0181-the-activation-code-names-its-cell.md)); type it with the prefix.
3. On any device on the store's LAN, open the store server's address in a browser. An unactivated box
   lands straight on **`/setup`**; type the code there. The **store server** — not the browser —
   exchanges it with the cloud for a credential and keeps it in its own OS keyring, then restarts
   itself — the screen says so and waits — so that its config, heartbeat and order-relay loops start
   with the new credential; they run at boot behind the activation gate. A spent code is refused
   ([ADR-0050](../adr/0050-activation-code-exchange.md)). The screen groups the symbols as printed,
   keeps a cell prefix exactly as typed, and the store server folds the ambiguous glyphs
   (`I`/`L` → `1`, `O` → `0`) and checks the code, so a typo is caught on the counter rather than
   after a round-trip. A code whose prefix names another cell is refused with that cell's address:
   the box was set up for the wrong cloud.

   **If the screen warns that other accounts can read this store's data,** the directory that holds
   the database is open to other accounts on the store server's computer. On Windows that is any box
   not yet set up as [ADR-0174](../adr/0174-a-windows-store-keeps-its-state-to-its-own-service.md)
   describes; on Linux, a state directory that grants anything to group or others. Run the installer
   again on that computer, as an administrator. The store server checks at every start and every time
   this screen asks, and says it once in its log at start; it never names the file or the account.

   **If the screen says the store server does not trust the cloud's certificate,** the handshake
   failed before the code reached the cloud. A cloud whose certificate comes from the company's own
   CA (`TLS_MODE=byo-cert`) needs that CA named in the store server's `config.toml` as
   `cloud_ca_file` ([`deploy/edge/README.md`](../../deploy/edge/README.md#a-cloud-on-a-private-ca-cloud_ca_file));
   otherwise something on the shop's network is intercepting HTTPS. **If it says the cloud could not
   be reached,** check the box's internet connection and the `cloud_url` in `config.toml`. Either
   way the store server's log says the same, with the underlying error.

> **One credential per box, not one per device.** This is the thing to get right, because the console
> will happily issue a code per named device and only the first one typed can ever be redeemed. The box
> holds a single `DeviceCredential`; a second code presented to an already-activated store is refused
> `409`. So issue **one** code, for the store server, and let the named printer and kitchen-display
> rows in the registry be what they are — inventory, not credential holders. Per-device cloud
> credentials are a recorded, deferred end state
> ([ADR-0041](../adr/0041-device-onboarding.md)), not what this release does.
>
> `-SyncKey` does **not** substitute for this. The scoped store key authenticates the box to `/sync`;
> the boot gate reads the *device credential*, and with no credential the loops are not spawned at all.

> **Status today.** Activation and the cloud loops are composed into the shipping `pos_edge` binary
> (roadmap-v3 E1/E2/E3, [ADR-0086](../adr/0086-edge-keyvault-and-activation.md),
> [ADR-0087](../adr/0087-edge-relay-and-event-publish.md)): with `cloud_url` set in `config.toml`, the
> box serves `/setup` and `POST /api/activate`, stores the credential in the OS keyring, and — once
> activated — pulls config, heartbeats, and pulls its cloud-placed orders automatically.
>
> The store's scoped key must carry **`relay_orders` as well as `read_config`**; with only the latter
> the relay is dark and the edge logs a `403` on every pull — which is exactly the symptom *Reading the
> boot log* above exists for, because the box otherwise looks healthy. On a **headless Linux** box
> the credential survives a reboot: the Linux installers set up a vault key sealed with
> `systemd-creds` ([ADR-0151](../adr/0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md),
> [`deploy/edge/README.md`](../../deploy/edge/README.md)). A box installed before them keeps it in the
> kernel keyring, which a reboot empties, until its installer runs again. The proof on real hardware
> is [`gate-register.md`](../gate-register.md) row P2.

## Step 4 — Publish the store's configuration

Configuration is **authored on the screen that owns it and published from there** — there is no
single form to fill in. The store pulls each new version over its sync channel and hot-reloads it,
keeping the last-known-good if a version is rejected
([ADR-0004](../adr/0004-cloud-owned-configuration.md)). With the store in context:

| Screen | Publishes | Needed to sell? |
|---|---|---|
| **People** | the staff roster and what each role may do | **Yes** — nobody can sign in without it |
| **Menu** (Items → Modifiers → Menus) | the priced catalogue, compiled per channel | **Yes** — nothing to ring up without it |
| **Tax rates** | the class × channel grid | **Yes**, anywhere a receipt must be right |
| **Settings → Store profile and language** | country, currency, timezone, business-date cutoff; the till's cash rounding, quick-cash notes and the notes and coins a drawer is counted by (the country's list unless the store sets its own; blank means no counter, [ADR-0186](../adr/0186-a-drawer-is-counted-by-denomination.md)); the receipt's seller identity, each saved as a draft and applied from the group. Choosing the **Country** fills its country pack (currency, display language, quoting posture, cash rounding, quick-cash notes, counting list, timezone, registration label) into every field nobody has set — blank, still the framework default on a store that has published nothing, or still the previous country's pack value — and says what it filled and what it kept; the **Fill every field from this country** button under it takes the whole pack, keeping only a registration label somebody typed. The timezone and the label are the console's per-country suggestions (Asia/Tokyo and 登録番号 for Japan, Asia/Kolkata and GSTIN for India), because the compiled pack carries neither. The reference country (ZZ) is offered only on a development build. Applying a country the store did not have also writes the pack's settings that no scope sets, at the store's scope, and keeps any set otherwise, saying which — in Vietnam, 20,000 ₫ as the over/short past which a drawer close asks a reason ([ADR-0183](../adr/0183-a-country-pack-seeds-a-new-stores-settings.md)). Check rounding and notes before applying: Vietnam's pack rounds cash to 1,000 ₫ | **Yes** — `country_code` is required ([ADR-0114](../adr/0114-region-is-required-recorded-visible.md)) |
| **Event retention** (`/store-settings`, opened from **Settings**) | how many days the store PC keeps synced events (90 unless set, [ADR-0145](../adr/0145-the-edge-keeps-events-until-synced-and-n-days-old.md)) | No — it can stay at its default |
| **E-invoices** | the store's e-invoice symbol, written on its own `einvoice` node, checked against its country and audited ([ADR-0225](../adr/0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md) decision 2). The screen shows the symbol published now and the store's history, and **Allocate the next symbol** gives the next one of the country's rule that no store of the tenant used ([ADR-0240](../adr/0240-the-cloud-allocates-each-issuing-points-invoice-symbol.md)). Where `einvoice.symbol_allocation` is automatic, as Vietnam's pack seeds, the cloud does this by itself when the store's box is activated, and again when a lease bump replaces the box. In Vietnam it is a form digit and six characters such as `1C26MAA`; which letters to use is to be confirmed by legal or the accountant. A replaced box needs a new symbol | **Yes, in Vietnam** — a store that issues e-invoices refuses to take payment until it has a symbol (`409 E_INVOICE_SYMBOL_MISSING`) |
| **Devices → Terminals** | one terminal for each till, and the receipt printer whose cash drawer it opens | **Yes, to take cash** on a store that keeps a drawer for each till, which is every store the wizard creates: a device takes cash only once it is bound to a terminal (Step 5) |
| **Floor** and **Kitchen stations** | areas, tables, stations, and what routes where | Dine-in only |
| **Settings** › Features | the capability flags, saved as a draft and applied | No |
| **Settings** › Advanced: the raw configuration | the version history with diff and rollback | No, but it is where you go when a publish went wrong |
| **Settings** › Sales channels and payment methods, **Inventory**, **Reason codes** | their own nodes | No — add them when the shop needs them |
| **Shared settings** | each value a store may run differently ([`configuration.md`](../configuration.md)), written once for every store, a brand, a store group or this store, and published to every store it reaches as it is saved | No — a store runs each default until a value is set, and a store the wizard created already has the owner's new-store values |

Author in that order. Items before Menus (a menu places items that must exist), and tax classes
before items (an item names one). A tenant the console creates already has six roles in **People**
to assign — owner (HQ), manager (Quản lý cửa hàng), supervisor, cashier, server and cook, named in
the language the console was shown in — each granting what the permission catalogue's defaults say;
rename, change or archive them there ([ADR-0158](../adr/0158-the-till-enforces-each-persons-own-permissions.md)).
An older tenant adds the ones it lacks with **Thêm vai trò mẫu** on the same screen
([ADR-0266](../adr/0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md)).
A store the wizard creates checks each person's own permissions from the start, so assign every
person a role before the store opens. **Store groups** publishes one node to a whole set of shops at
once ([ADR-0122](../adr/0122-a-store-group-is-a-delivery-cohort.md)), which is how the second and later
stores of a brand skip most of this step. People work the same way: someone assigned in **People** to
every store is on a new store's roster from its first people publish, and someone assigned to a store
group is on it as soon as the store joins the group, with no assignment of the store's own.

**The permissions node is not optional and neither is the menu.** A freshly installed store boots with
an *empty* roster and an *empty* catalogue. Without the permissions publish, every sign-in answers the
same `401` as a wrong PIN — there is no roster to check the PIN against — and without a menu there is
nothing to price. That is why this step is ahead of Step 5 rather than after it. The sign-in screen
says so when nobody on the store has a PIN (`sign_in_ready` on `GET /api/session` is `false`): *nobody
can sign in on this store yet*, with the steps in **People** — set the PIN, assign the person to the
store, **Publish to store**. The staff code and PIN a cashier types are the ones set there, not a
console login.

Watch the box take it: *Reading the boot log* above shows the pull. The interval is 30 seconds, so a
publish reaches a healthy store inside a minute.

## Step 5 — Start selling

Open the store UI from a device on the same LAN. It needs the pairing URL, and on a store server there
is no screen to read it off — so read it from the box:

* **Windows** — the installer prints it before it exits, completed with the PC's LAN address, above
  a summary of everything that can stop a till reaching the store (`deploy/edge/README.md`, *Read
  the summary it ends with*). Later, read it with
  `Get-Content C:\ProgramData\pos-edge\pairing-url.txt`: if it holds only `/pair?code=…`, put
  `http://<the PC's IPv4 address, from ipconfig>:8787` in front.
* **Linux** — `journalctl -u pos-edge | grep pair`.

Either way it is `http://<ip>:8787/pair?code=NNNNNN` (or `https://<host>/pair?code=NNNNNN` on a store
given a public origin, [ADR-0111](../adr/0111-a-second-origin-may-address-the-edge.md)). Scan it, or
type `IP:8787` and the six digits ([ADR-0030](../adr/0030-pairing-and-offline-auth.md),
[ADR-0117](../adr/0117-a-headless-store-keeps-a-log.md)). Then sign a cashier in with their PIN, open
a table, ring up an item. **Unplug the network — it keeps working.**

**Bind each till to its terminal before it takes cash.** A store that keeps a drawer for each till
(`shift.drawer_model`, [ADR-0167](../adr/0167-a-till-has-its-own-cash-drawer.md)), which is what the
wizard gives a new store, takes cash only at a device bound to a terminal: until then the till's
**Shift** screen says the device is not one of the store's tills and opens no drawer, and cash is
refused. So, once the terminals from Step 4 are published, on each till sign a manager in, open
**Devices**, and under **This device** choose the terminal it is. The shift screen then shows that
till's own drawer.

> **The boot code pairs the first device. After that, mint from inside the store.**
>
> The boot code is minted once when the process starts, lives **five minutes**, and is single-use;
> redeeming it deletes the file. A code that is wrong, spent or expired is refused on the pairing
> screen with where the next one comes from — the two ways below. For the **second and every later** device you do not restart
> anything: on a till that is already paired, with a **manager signed in**, open **Devices** in the
> top bar and choose *Get a pairing code*. The six digits appear on screen, along with the URL to
> open on the new tablet and the same URL as a **QR code** for its camera
> ([ADR-0118](../adr/0118-one-credential-per-box-and-the-cloud-learns.md),
> [ADR-0139](../adr/0139-the-till-draws-the-pairing-code-as-a-qr.md)). Open Devices by the store
> PC's network address rather than `localhost` — the link is built from the address the screen was
> opened at, and the screen says so if that address is one a phone cannot reach.
>
> The same screen lists the **printers** this store's configuration publishes, with *Print a test
> page* on each (manager only). The page names the printer and goes out the way a receipt does —
> directly, or through the terminal that owns it — and says whether this PC has the fonts to print
> Vietnamese.
>
> That code replaces whatever was live, including the boot one — the store never holds two at once.
> It needs the `ManageDevices` permission, so a waiter's tap cannot admit hardware; if the button
> answers *"needs a manager signed in on this device"*, that is standing missing, not a broken
> pairing.
>
> **Restarting still works and is still the fallback** — for a store with no till paired yet, or one
> whose only manager is not there. It costs every till's and kitchen display's live session and
> forces the outbox to drain, so do it outside service hours. On Windows: `sc.exe stop pos-edge` then
> `sc.exe start pos-edge`. On Linux: `sudo systemctl restart pos-edge`.

This is the milestone that matters: the store can trade, and from here it trades whether or not the
cloud is reachable. What it needed first was a published configuration — the roster it authorises
sign-ins against and the menu it prices from both arrive in Step 4, and are empty until then.

### Trust this store (HTTPS on the store LAN)

Once the store's `store_lan_tls` node is `OFFERED` or `REQUIRED`
([ADR-0281](../adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)), the pairing
screen shows **Trust this store** before the code. It shows the store's certificate fingerprint:
compare it with **POS Console → Devices** and install only if every character matches.

* **Android:** **Download the certificate**, then Settings → Security → Encryption & credentials →
  Install a certificate → CA certificate, and choose `pos-store-lan-root.crt`.
* **iPhone and iPad:** **Download the profile**, install it under Settings → General → VPN & Device
  Management, then switch on full trust under Settings → General → About → Certificate Trust
  Settings. The profile alone is not enough.
* **A managed device (MDM):** push the root (the PEM from `/api/pair/ca`) as a
  trusted root through the MDM, and choose **Managed device (MDM): skip**.

Then **I installed it, continue**: the tablet moves to `https://<store server>:8443` and pairs there.
A tablet already paired over HTTP moves on its own once it trusts the root, keeping its pairing.
While the store is `OFFERED`, a device that cannot trust the root yet keeps working over HTTP; under
`REQUIRED` it cannot skip the step.

---

## Retiring a till that was lost or replaced

A tablet pairs once and stays paired: pairings are durable by design
([ADR-0091](../adr/0091-durable-edge-auth-state.md)), so nothing expires them and a restart no longer
unpairs the store. That is the right default for a shop that reboots mid-service, and it means a
tablet that walks out of the building keeps working until somebody retires it.

Sign in on any paired device as somebody whose role grants `admin.device.manage` — the Manager and
Owner roles do by default — and open **Devices** in the top bar:

1. Every device the store has admitted is listed, newest first, with the moment it paired. The
   tablet you are holding is marked **This device** — that is the one row not to retire by accident.
2. **Retire** the row that is gone, then confirm. Its token stops resolving at once and does not come
   back after a restart. Everyone else keeps trading.
3. If you cannot tell which row is the missing tablet, **Retire every device** is the break-glass, and
   it is still the most expensive thing on this screen: type `ALL` to confirm, and **every till stops
   working at the same instant** — including the one you are holding, which signs you out. Recovering
   means pairing the first till from the boot code (so: restart the store server), and only then can
   *Get a pairing code* on that till admit the rest. Retire one row at a time wherever you can tell
   which one it is; save `ALL` for the case where you genuinely cannot.

The edge does not know a device's *name* — device names live in the cloud's approved-device registry,
and a store that has never synced has none — so the pairing moment and the **This device** mark are
what tell the tills apart. Retiring needs that signed-in manager, as getting a pairing code does
([ADR-0158](../adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 8): the store
server checks the staff roster the console published, which works offline, so a waiter's tablet
cannot retire every till in the store. Every retirement is written to the store's log.

If a retirement answers an error, the store server could not write its durable device table — the
tablet may still be paired after a restart. Try again rather than assuming it is locked out.

---

## Replacing the machine

A store server is cattle, not a pet ([ADR-0003](../adr/0003-cattle-not-pets.md)): the shop's identity
lives in the cloud, so replacing the box is a re-install and not a recovery. What follows is the same
procedure whether the machine died overnight or is being retired on schedule.

**Start in the console: Stores → the store's row → "Move to a new box".** That drawer is where the
files come from, and it exists because they used to come only from the new-store wizard — which
would have meant creating a *second* store to get an installer for an existing one. It leads with
what a dead machine takes with it, because two of the four things are not in any file:

| | Recovery |
| --- | --- |
| Which store this is, and which cloud it dials | **Regenerated.** A pure function of the registry row and this cloud's own origin. |
| The store's sync key (`POS_EDGE_SYNC_KEY`) | **Not needed** since [ADR-0143](../adr/0143-the-device-credential-syncs-and-events-travel-over-https.md): the new box syncs with the device credential its activation mints. If the store uses a key anyway, re-issue it: it is shown once and stored hashed. The drawer issues a fresh one, scoped to the store with `read_config` + `relay_orders`. |
| The device credential activation minted | **Gone.** It never left the old machine — it is in *that* machine's OS keyring ([ADR-0086](../adr/0086-edge-keyvault-and-activation.md)), not in a file and not on any screen. |
| The store's event log (`store.sqlite`) | **Gone, in part.** Everything already published is safe in the fleet stream; anything still in the outbox is not — unless the store has a sealed archive ([ADR-0124](../adr/0124-a-store-that-can-be-restored.md)), which recovers everything up to when it was taken. |

Then, on the new machine:

1. **Run the installer** the drawer gave you, with the binary. Same script as a first install and
   safe to run twice.
2. **Read the boot log** and find `pos_edge listening` (§"Reading the boot log").
3. **Activate it.** This is the step that is easiest to miss, and the reason the drawer leads with
   prose: a replacement box installs cleanly, boots, serves `/setup` — and will not sell, because
   the boot gate reads a device credential it does not have. Issue a new activation code on
   **Activation** and type it on the new box's `/setup`. A fresh code can always be minted for a
   device slot; the `409` you may have read about is the *edge* refusing a second code for a box
   that is already activated, which a new machine is not.
4. **Pair the tills.** The installer prints the pairing URL; the log holds it too.
5. **Take the old machine off the network, and revoke its key** on **API keys**. Issuing a new key
   does not disable the old one. Since
   [ADR-0123](../adr/0123-a-superseded-box-opens-nothing-new.md) the bumped lease does stop the old
   box **opening** anything new — no new table, no new counter order, no new shift, and no channel
   order from the relay — but it deliberately lets the tables it already holds finish and settle, so
   nobody's dinner is stranded on it. It is still not a substitute for unplugging the thing: while
   it is powered on it is still finishing orders and still minting receipt numbers. Unplug or wipe
   the one you replaced; do not leave it running "just in case".

**Do the bump before you activate the replacement.** In that order the new box takes the store's
current generation on first sight and is the store. The other way round it takes the old generation,
and the bump then supersedes the machine that is actually trading.

**The bump also tells the new box where its receipt numbers start**
([ADR-0149](../adr/0149-a-replacement-box-numbers-above-what-the-cloud-has-seen.md)). It publishes the
highest receipt number the cloud has seen from this store as `receipt_floor`, in the same version as
the lease, and the new box raises its counter above it on the pull that makes it the store. A box
restored from an older archive therefore skips the numbers issued since, rather than printing them a
second time. What the cloud cannot know is a receipt the old box issued offline and never synced; the
[replace-a-store-box guide](replace-a-store-box.md) covers that case.

**Recovering what the old box had not published.** Two routes, in order of preference:

- **If the old disk is readable**, copy `store.sqlite` across before starting the new server. This
  is the most complete route, because it is the state as of the moment the machine died.
- **If it is not**, restore the store's most recent sealed archive
  ([ADR-0124](../adr/0124-a-store-that-can-be-restored.md)) with the store's archive key. The
  archives are the ones the old box shipped on its own, filed under
  `stores/<STORE_ID>/archives/<taken_at>.p4p` in the cloud's object store; the key is the one that
  store minted on its first archive, which the cloud holds wrapped and hands back over
  `POST /sync/stores/<STORE_ID>/archive-key` with the store's scoped key. Take the newest archive
  whose `taken_at` is before the machine died:

  ```
  POS_EDGE_ARCHIVE_KEY=<64 hex characters> \
    pos-edge archive verify --store <STORE_ID> --archive store-2026-09-10.p4p
  POS_EDGE_ARCHIVE_KEY=<64 hex characters> \
    pos-edge archive open   --store <STORE_ID> --archive store-2026-09-10.p4p --into store.sqlite
  ```

  Run `verify` first — it opens the archive and runs SQLite's own integrity check over what came
  out, which is how you learn the archive is a database rather than a file. An archive is bound to
  its store, so the wrong `--store` refuses rather than restoring the wrong shop. What it cannot
  recover is anything the store did **after** the archive was taken; the recovery point is one
  archive interval, and [ADR-0124](../adr/0124-a-store-that-can-be-restored.md) says so plainly.
  The key never goes on the command line — it is in `ps` output there.

Either route is safe for the lease: **activation forgets any lease generation the restored database
carried**, so the replacement does not inherit the dead box's identity and refuse to seat a table
(ADR-0123). That is also why step 3 is not optional on a box built from a copied or restored disk —
without the activation, the inherited generation stands.

## The store is online

It trades offline, it is named in the registry, it is activated, its tills are paired, and it takes
configuration from the cloud.

## Where to next

- **Connect a payment terminal, courier, or marketplace** → [Write an adapter](write-an-adapter.md).
- **Support a new country** (tax invoices, locale, local vendors) → [Add a country module](add-a-country-module.md).
- **Deploy or operate the cloud tier** → [deploy runbook](../deploy-runbook.md).
