# Running `pos_edge` as a service

**Status** Accepted · **Owner** @maintainers-cloud · **Last reviewed** 2026-08-19

The store binary runs unattended on a mini-PC ([ADR-0003](../../docs/adr/0003-cattle-not-pets.md)), so
it is installed as an operating-system service that starts on boot and restarts on crash. The binary
itself is service-agnostic: it reads `POS_EDGE_CONFIG`, logs through `tracing`, and shuts down
gracefully on Ctrl-C or `SIGTERM` (`crates/pos-edge/src/server.rs`).

That is all **systemd** needs, because journald captures the process's output. It is **not** all the
Windows **Service Control Manager** needs: a service SCM starts has no console, so that output is
discarded — and with it the pairing code, which is minted once per process start and which no route
mints a second time. A store installed without a log file could therefore not be paired with at all.
`POS_EDGE_LOG_FILE` and `POS_EDGE_PAIRING_FILE`, both set by the generated Windows installer, are what
close that ([ADR-0117](../../docs/adr/0117-a-headless-store-keeps-a-log.md)); see *Reading the log*
below.

## Linux — systemd

Use [`pos-edge.service`](pos-edge.service). The install steps are in its header comment. On stop,
systemd sends `SIGTERM`; the edge drains in-flight requests before exiting, so a committed sale is
durable and an interrupted one was never acknowledged.

To turn a stock Ubuntu 24.04 machine into a dedicated store box in one step, with an
optional full-screen till and a first boot that claims itself from the console, use
[`deploy/appliance/provision.sh`](../appliance/provision.sh); the
[appliance guide](../../docs/guides/appliance.md) walks through it. It lays out exactly this unit.

### The binary lives under the state directory

`ExecStart` is **`/var/lib/pos-edge/bin/current`**, a symlink, not `/usr/local/bin/pos-edge`
([ADR-0055](../../docs/adr/0055-edge-ota-updater.md) Amendment 1). The unit runs the store as an
unprivileged user under `ProtectSystem=strict` and `NoNewPrivileges`, which make everything outside
its `StateDirectory` read-only to the process — so an over-the-air update cannot write
`/usr/local/bin`, and giving it that privilege would let a compromised till replace system binaries.
The layout:

```
/var/lib/pos-edge/bin/current      -> slot-a | slot-b   what systemd starts
/var/lib/pos-edge/bin/previous     -> slot-a | slot-b   where a rollback goes back to
/var/lib/pos-edge/bin/slot-a       a version, mode 0755
/var/lib/pos-edge/bin/slot-b       the other one
/var/lib/pos-edge/bin/unconfirmed  present while a new version has not booted healthy yet
/var/lib/pos-edge/store.sqlite.pre-update   the database as it was before the install
```

`/var/lib/pos-edge` is mode **0700**, readable by `pos` alone, and the unit's `UMask=0077` keeps
everything the edge creates in it private ([ADR-0174](../../docs/adr/0174-a-windows-store-keeps-its-state-to-its-own-service.md)
decision 6): the database holds token digests, staff sessions and subject rows. The unit's
`StateDirectoryMode=0700` and the installers both set it, so a box set up before this is closed the
next time its installer runs. Read the files as root; the edge's log is in the journal, not here.

An install writes the spare slot, retargets `current` with one atomic `rename(2)`, and **exits**;
`Restart=always` is what turns that exit into a start on the new binary. If a committed version
never reaches a healthy boot, the edge counts its attempts, and past three it points `current` back
at `previous`, restores the `.pre-update` database and exits again — so a bad release heals itself
instead of needing somebody at the shop.

**How the edge exits says why** ([ADR-0113](../../docs/adr/0113-the-host-agent.md)):

| Code | Meaning |
|---|---|
| `0` | Stopped, and its outbox drained |
| `10` | Restart wanted: an update was installed, or a bad one rolled back |
| `11` | Stopped with events still in the outbox |

With code `11` the events are safe in `store.sqlite` and go out at the next start. The edge also
writes `drain-status.json` beside the database: the store, the outbox depth it stopped at, the drain
budget and time spent, and when it finished. The unit lists `10` and `11` under `SuccessExitStatus`,
so an update is not logged as a failure. A hosted placement's host agent reads the code and the file
before it removes a container's volume. The Windows service reports `0` for a stop either way,
because a non-zero code there runs the failure action and would start a stopped store again.

`/usr/local/bin/pos-edge` is still worth keeping: it is the operator's rescue copy and what
`pos-edge --self-test` is run from by hand. It is simply not what the service runs.

**A box laid out the old way keeps trading.** With no `bin/current` the edge logs that it found no
layout and starts no updater; everything else — pairing, selling, config-pull, heartbeat, the relay
— is unchanged. To migrate an existing store, follow the unit's install block (create `bin/`, copy
the running binary to `slot-a`, link `current` at it) and change `ExecStart`.

### The device credential survives a reboot: seal a vault key

On Linux the edge keeps its device credential in the kernel keyring unless the service is given a
**vault key** ([ADR-0151](../../docs/adr/0151-a-headless-linux-box-seals-its-secrets-with-systemd-creds.md)),
and the kernel keyring is empty after a reboot: a box that lost power comes back asking for a new
activation code. With a vault key sealed by `systemd-creds` (the machine's TPM2 when it has one,
systemd's host key otherwise) the edge seals its secrets under it in `/var/lib/pos-edge/vault`, and
they survive. It needs systemd 250 or later, which Debian 12 and Ubuntu 24.04 have. Both Linux
installers (the console's `install-pos-edge.sh` and `deploy/appliance/provision.sh`) set it up; a
box installed before them gains it when its installer runs again, which restarts the service and
keeps the activation. An installer that cannot seal a key leaves the drop-in out and says so, and
the box stays on the kernel keyring. By hand, as root, beside this file:

```
install -d -o root -g root -m 0755 /usr/local/libexec/pos-edge
install -o root -g root -m 0755 pos-edge-vault /usr/local/libexec/pos-edge/pos-edge-vault
/usr/local/libexec/pos-edge/pos-edge-vault seal
install -d -o root -g root -m 0755 /etc/systemd/system/pos-edge.service.d
install -o root -g root -m 0644 pos-edge.service.d/vault.conf /etc/systemd/system/pos-edge.service.d/
systemctl daemon-reload && systemctl restart pos-edge
```

`seal` says whether it used a TPM2; without one, a copy of the disk can open the key. (Skip it when
building an image: `unseal` seals a key of the machine's own at its first boot.) The start-up log
then says `secrets are sealed under this machine's vault key`. An activated box keeps its
activation: the credential moves from the keyring into the sealed store the first time it is read.
Running `seal` again keeps a key that still unseals.

If the log says instead that **the vault key could not be used**, the counter keeps trading and
cloud sync waits. Run `pos-edge-vault seal` again: it replaces a key that no longer unseals (after a
cleared TPM, or on a disk moved from another machine), and moves the old key and the secrets sealed
under it aside as `*.unopenable-<time>`. Then restart the service and activate the box again. If the
failure was one that passes, moving both back and restarting brings the old activation back.

## Windows — a service

Windows is a supported store OS, and the binary speaks the Service Control Manager's protocol itself
(roadmap **E4**, `crates/pos-edge/src/service.rs`): started by SCM it reports `RUNNING`, a stop
drains in-flight requests exactly as a `SIGTERM` does on Linux, and a machine shutdown is treated as
a stop. Started from a console it notices that SCM is not there and runs in the foreground, so
`pos-edge.exe --self-test` and an operator's manual run are unchanged. **No third-party wrapper is
needed.**

### Get `pos-edge.exe`

From the **GitHub Release** for the version you are installing:
`pos-edge-vX.Y.Z-x86_64-pc-windows-msvc.zip` (or the bare `.exe` beside it). Verify the `.minisig`
first — the edge does the same before it installs an update
([ADR-0047](../../docs/adr/0047-minisign-verification.md)), and
[`docs/release-runbook.md`](../../docs/release-runbook.md) has the one-line check.

A binary you built yourself with `cargo build --release -p pos-edge` runs, and is the right thing for
a bench test, but it carries **no release stamp and no signature**: the fleet console cannot tell
which version it is ([ADR-0078](../../docs/adr/0078-sync-and-ota-closure.md)) and it is not what a
shop should be trading on.

### Use the installer

`install-pos-edge.ps1`, beside this file, does the whole install. Run it in an elevated PowerShell:

```
powershell -ExecutionPolicy Bypass -File .\install-pos-edge.ps1 `
    -Binary .\pos-edge.exe -StoreId 01J... -CloudUrl https://cloud.example.com -SyncKey <the store's key>
```

The new-store wizard's Handoff screen hands out the same script with the store's values already in
it, so a technician runs one command with no arguments to get wrong. Both are emitted by
`dashboard/src/installers.mjs` and parsed by the `build (windows-2022)` CI job before they can ship.
Running either twice is safe.

Prefer it over the by-hand recipe below, which is here to say what the script does and to be
debuggable when something is already half-installed. **Three of its lines are easy to get wrong, and
each has a silent failure mode**, which is the reason the script exists:

```
sc.exe create pos-edge binPath= "C:\ProgramData\pos-edge\bin\current" start= auto
sc.exe description pos-edge "POS Store Server (pos-edge)"
sc.exe failure pos-edge reset= 86400 actions= restart/5000/restart/5000/restart/30000
sc.exe start pos-edge
```

* **`binPath` is `bin\current`, not the binary.** `current` is the symlink the edge retargets when it
  installs an update (ADR-0055 Amendment 1). A service registered straight onto `pos-edge.exe`
  trades perfectly well and silently never self-updates — the same mistake the Linux installer
  exists to prevent.
* **`config.toml` needs an absolute `store_path`.** SCM starts a service in `C:\Windows\System32`,
  and a relative path is resolved against the working directory, so the default `store.sqlite` puts
  the store's database — and `bin\`, which is derived from the database's parent — under `System32`.
  The systemd unit sets `WorkingDirectory=` and has no equivalent problem. Write
  `store_path = "C:\\ProgramData\\pos-edge\\data\\store.sqlite"` (TOML, so the separators are doubled).
  With the database in `data\`, the edge keeps its update slots in the `bin\` beside `data\`, not
  inside it.
* **The `failure` line is not optional.** See below.

There is a fourth line, and it is not an `sc.exe` one — **the port**:

```
New-NetFirewallRule -DisplayName 'pos-edge (TCP 8787)' -Direction Inbound -Action Allow `
    -Protocol TCP -LocalPort 8787 -Profile Private
```

Defender Firewall drops an inbound connection to a port no rule names, silently and with no log line
on either side, so a box that is installed and running correctly answers no till on the floor. The
installer adds this rule and re-runs move it rather than adding a second one; `-Profile Private` is
the whole of the judgement in it — plain HTTP on the shop LAN has no business being reachable from
whatever network the machine is plugged into next, and `Domain` is left to an estate's group policy.
A firewall that is off, policy-driven, or a Windows build without `NetSecurity` gets a warning and
the install continues: the service runs either way, and it is the port that needs attention.

`POS_EDGE_CONFIG` and the store key go in the service's own registry key, not in a machine-wide
variable — the next section says why.

### Its own account, and state only it can read

The installer runs the service as **`NT SERVICE\pos-edge`**, Windows' virtual account for this
service, and splits the state directory so other local accounts cannot copy the database
([ADR-0174](../../docs/adr/0174-a-windows-store-keeps-its-state-to-its-own-service.md)):

| Path | Holds | Who can read it |
|---|---|---|
| `C:\ProgramData\pos-edge\` | `config.toml`, the rescue `pos-edge.exe` | SYSTEM and Administrators (full), the service and Users (read) |
| `bin\` | the update slots | as its parent, and the service may modify |
| `data\` | `store.sqlite` and its WAL files, the sealed vault (`vault\`, `vault.key`), `pairing-url.txt` | SYSTEM and Administrators (full), the service (modify). **Nobody else** |
| `logs\` | `pos-edge.log`, `pos-edge.log.1` | as its parent: the service may modify, Users read |

- **One path.** The state lives at `%ProgramData%\pos-edge` and nowhere else. `-Root` is still
  accepted, but any other value stops the installer before it changes anything. So does a directory
  there that is a link or junction, or that is owned by an account other than SYSTEM or
  Administrators.
- **An existing box moves on a re-run.** The installer stops the service and moves the database, with
  its WAL files, into `data\` and the logs into `logs\`. If the database cannot move, everything it
  moved goes back and the store keeps its old layout. It then starts the service **once more as
  LocalSystem**, so the store server seals the secrets it kept in LocalSystem's Credential Manager
  into `data\vault`, under a key it protects with DPAPI for this machine. It stops it again, sets the
  permissions, reads them back with `Get-Acl`, grants the service `SeCreateSymbolicLinkPrivilege` in
  local security policy, restricts it to that and `SeChangeNotifyPrivilege` (`sc.exe privs`), moves
  it to `NT SERVICE\pos-edge` and starts it.
- **Any failure keeps LocalSystem.** LocalSystem can still read everything, so the store keeps
  trading, and the summary says what failed. A box that is never re-installed keeps working on its
  old layout, and its setup screen warns that its state is open to other accounts.
- **The pairing file is for administrators only.** Read it from an elevated window, or from the
  installer's own output. The log stays readable by a standard-user till account.

| Line | What it means | What to do |
|---|---|---|
| `ok pos-edge runs as NT SERVICE\pos-edge…` | The account, the permissions and the privilege are in place and read back as they should. | Nothing. |
| `FAIL the store did not answer on its first start as LocalSystem` | The start that moves the secrets did not come up. Nothing else was changed. | The first error in `logs\pos-edge.log` is the cause. Fix it, then run the installer again. |
| `FAIL the store made no vault key…` | The release running is older than the installer and ignores the vault settings, so the installer removed them again. | Update the store, then run the installer again. |
| `FAIL the store could not move every secret out of Credential Manager` | One secret did not read back from the vault, so its Credential Manager copy was kept. | The log names it. Run the installer again. |
| `FAIL the permissions did not come out as ADR-0174 sets them…` | `Get-Acl` read back an ACL the table above does not allow, for example inherited by group policy. | The line names the path and the account. Fix it, then run the installer again. |
| `FAIL icacls … failed`, `FAIL sc.exe … failed` | A Windows tool refused. | The line gives the exit code and the tool's message. |
| `FAIL could not move the database into …data` | A database file is open, or `data\` already has one. | Close what holds it, then run the installer again. |

### Read the summary it ends with

The installer ends with **`pos-edge setup summary`**: one line per thing that can leave a store
unreachable, each `ok`, `note`, `WARN` or `FAIL` and each saying what to do. Nothing in it fails the
install. The service is registered either way, and most of these are fixed on the PC, not by running
the installer again.

| Line | What it means | What to do |
|---|---|---|
| `ok pos-edge X is answering on port P for store S` | The store is up, on release X. | Nothing. |
| `ok upgraded from X to Y` | The PC ran an older release than the one-file installer carries, so the installer put its own in place, through the edge's update steps (below). X stays beside it as `bin\previous`. | Nothing. |
| `WARN could not put Y in place of X…` | The carried release failed its self-test on this PC, or a file could not be written. X still runs. | The edge's reason is on the line. `pos-edge.exe --self-test` in the state directory shows a self-test failure. The release can still reach the PC over the air. |
| `note Y was put in place of X just now and is on trial…` | The new release has not answered yet. If it cannot start three times, the service puts X back by itself. | The log lines above say why Y did not start. Run the installer again after two minutes to see which release answers. |
| `note this PC already had pos-edge and runs X…` | A re-run keeps the binary the edge runs when the installer's release is not newer, so an older installer never downgrades a shop that updated itself over the air. It is also kept when the old process was not answering as the installer started, because its release was unknown. The installer's copy then goes to `pos-edge.exe`, the rescue copy, only. | Do what the line says: run the installer again, or roll the newer release out from the console's OTA screen. |
| `FAIL port P is already in use by NAME (PID n)` | Another program listens on the store's port, so the edge cannot. | Stop that program, or give the store another port. |
| `FAIL nothing answered on port P within 30 seconds` | The edge did not come up. The installer prints the last 20 lines of `pos-edge.log` above the summary. | The first error in those lines is the cause. |
| `FAIL port P is answered by pos-edge X for store T` | A different store's edge holds the port, typically a copy started by hand. | Stop it, then `sc.exe start pos-edge`. |
| `FAIL sc.exe start pos-edge failed with code N` | The Service Control Manager refused the start. | The message after the code says why, for example 1058 when the service is disabled. |
| `WARN the old pos-edge process did not stop within 60 seconds` | A re-run could not restart the service cleanly. | If it is not running afterwards: `sc.exe start pos-edge`. |
| `WARN network 'N' is Public` | Windows puts a network it has not been told about on **Public**, and the firewall rule is on Private only, so no till can reach the PC. This is the likeliest cause of every till failing to connect to a healthy store. Only the adapters a till can reach the PC through, those with a default gateway, are checked: a VPN adapter on Public is as it should be. When no adapter has one, every network is. | Run the `Set-NetConnectionProfile` command the line gives, or open Settings → Network → Properties → **Private**. |
| `WARN network 'N' is a domain network` | The installer leaves domain firewall rules to group policy. | Allow the port there. |
| `FAIL cannot reach the cloud at URL` | Activation needs HTTPS to the cloud. | Check the connection, a proxy or a firewall. |
| `WARN this PC's clock is N minutes away from the cloud's` | TLS and activation fail on a clock that is far off. | Settings → Time & language → **Sync now**. |
| `WARN no network adapter with a default gateway is up` | Nothing on the shop LAN can reach the PC yet. | Connect it to the shop network, then read `pairing-url.txt` again. |

**A re-run carrying a newer release puts it in place.** Before it stops the service, the one-file
installer asks `/healthz` which release this store runs. If its own release is newer, it runs
`pos-edge.exe promote` from its rescue copy once the service has stopped. That takes the steps an
over-the-air install takes: back up the database, stage the binary beside `current`, run it as
`--self-test`, and commit, which leaves the outgoing release as `bin\previous` and the new one on
trial. The installer ends the trial when the new release answers `/healthz`. If it never does, the
service puts the old one back after three failed starts, as it would after a bad update. A release
that is older or equal is never put in place, and neither is one when the old process did not
answer, or answered for another store. The console's downloadable script passes no release of its
own, so it always keeps the binary.

**The pairing URL it prints is one a device can open.** The edge writes only `/pair?code=NNNNNN` when
it cannot name its own address (it listens on every interface and no `advertised_ip` is set), so the
installer completes it with each of the PC's addresses that has a default gateway. On a re-run it
deletes the previous process's `pairing-url.txt` before the start, so the code it prints is the one
the new process minted. It then waits for `/healthz` before it opens `/setup`: the service reports
`RUNNING` before the edge has opened its store and bound the port. The edge itself writes the pairing
file only after it has bound the port, so a box that cannot bind writes no code at all.

`dashboard/scripts/installer-behaviour.ps1` runs the installer against a fake Windows for each of the
cases above, and the `dashboard` CI job runs it on every pull request.

### The byte-order mark is not decoration

Both `.ps1` files here start with a UTF-8 BOM, and the generator puts it there deliberately
(`PS_BOM` in `dashboard/src/installers.mjs`). Do not strip it, and if you copy the script through
something that might — Notepad's "ANSI" save, a paste into a new file, a text-mode transfer — check
that it survived.

**Why.** Windows PowerShell 5.1, the edition a technician gets by typing `powershell`, reads a
script **without** a BOM as ANSI in the machine's code page rather than as UTF-8. PowerShell 7
(`pwsh`) reads it as UTF-8 either way. An em dash is `E2 80 94` in UTF-8; read as CP1252 — or
CP1258, on a Vietnamese install — those bytes become `â`, `€`, and `”`, and that last one is
U+201D, which PowerShell's parser accepts as a **double-quote string delimiter**. So one em dash
inside a single-quoted `Write-Host` opens a string that eats the rest of the line, and the script
dies before it runs a single statement:

```
Write-Host 'Now DELETE this installer â€” it contains the store key.'
                                                                     ~
The string is missing the terminator: '.
```

A store's own name is why writing ASCII-only prose is not the fix: the wizard bakes the name into
the script's help block, and `Bến Thành` mangles the same way.

**If you are holding a script downloaded before this was fixed**, re-save it with the mark rather
than editing it:

```powershell
$p = '.\install-pos-edge.ps1'
$text = [System.IO.File]::ReadAllText($p, (New-Object System.Text.UTF8Encoding $false))
[System.IO.File]::WriteAllText($p, $text, (New-Object System.Text.UTF8Encoding $true))
```

Running it under `pwsh` instead also works and needs no edit, but a shop that has only Windows
PowerShell is the case this exists for.

### The two secrets Windows has no `env` file for

The Linux unit reads `POS_EDGE_SYNC_KEY` and `POS_EDGE_NATS_URL` from `/etc/pos-edge/env`,
root-owned mode 0600. Windows has no such file and no `EnvironmentFile=`, and until now nothing here
said what to do instead — so a Windows store could be configured right and still never sync or
publish (production-readiness **D4**).

**Prefer the credential store.** The store's sync key belongs in Credential Manager, which is where
activation puts the device credential and where the edge looks first
([ADR-0086](../../docs/adr/0086-edge-keyvault-and-activation.md)). `POS_EDGE_SYNC_KEY` is a
**headless bring-up override**, exactly as on Linux.

When you do need the override, or the event-bus URL (which has no keyring slot), set them as
**service-scoped** values rather than machine-wide ones — a machine environment variable is readable
by every local administrator and shows up in process listings of unrelated services:

```
reg add "HKLM\SYSTEM\CurrentControlSet\Services\pos-edge" /v Environment /t REG_MULTI_SZ ^
  /d "POS_EDGE_CONFIG=C:\pos\config.toml\0POS_EDGE_SYNC_KEY=<the store's scoped key>\0POS_EDGE_NATS_URL=tls://:<token>@<your cloud host>:4222" /f
sc.exe stop pos-edge & sc.exe start pos-edge
```

`REG_MULTI_SZ` with `\0` separators is how SCM passes several variables to one service; the values
are then visible only to accounts that can read that service key, not to every process on the box.
Restart the service after changing them — SCM reads the value at start, not on the fly. This is
where `POS_EDGE_CONFIG` belongs too, and it is what the installer writes; a machine-wide
`setx POS_EDGE_CONFIG … /M` also works but is readable by every local administrator, and having both
leaves the next person guessing which one the service actually read.

### The `failure` line is not optional

It is the Windows counterpart of the unit's `Restart=always`, and without it the store does not come
back from an update or a crash. SCM has no "always restart" setting — it has **failure actions**, and
it applies them only when a service looks like it failed. So:

- An **install** retargets `bin\current` and exits with code **1**, which SCM reads as a failure and
  the action above restarts five seconds later, on the new binary. Exiting `0` would look like a
  deliberate stop and the shop would stay dark until somebody drove there.
- An **operator's `sc.exe stop`** exits `0` and the service stays stopped, which is what was asked
  for.
- A **failed start** — unreadable config, port already bound, a store database that will not open —
  also exits `1`, so the same action retries it rather than leaving a dead service.

`reset= 86400` means the failure count clears after a day, so three bad days in a row do not exhaust
the action list.

### Over-the-air updates on Windows

The slot layout is the same as on Linux and the same code lays it out; only the two primitives differ
(`CreateSymbolicLinkW` instead of `symlink(2)`, and no permission bit to set). Two things are worth
knowing:

- **Creating a symlink needs a privilege.** `SeCreateSymbolicLinkPrivilege` is held by
  Administrators and by `LocalSystem`. The installer grants it to `NT SERVICE\pos-edge` in local
  security policy before it moves the service to that account. A domain policy that sets this user
  right can take it away again, and then the box trades on the binary it has but cannot update itself.
- **Nothing in this repository has watched it happen.** The Windows CI job compiles the wrapper, so
  a rename or a signature change fails a pull request, and it now also *parses* `install-pos-edge.ps1`
  and the wizard's generated one, so a script that could not run at all cannot ship. Neither is the
  same as running them. That a real service reaches `RUNNING`, that a stop drains, and that a failure
  action restarts on exit code 1 are checks that need a Windows box with a service installed on it —
  a row in [`docs/gate-register.md`](../../docs/gate-register.md), not a claim made here.

A wrapper such as NSSM still works if you want its log rotation, but it is no longer what makes the
service run.

## Reading the log

Every diagnostic this document calls load-bearing — the `403`-on-every-poll below, the missing-font
warning, the over-the-air install trail — is a log line, and so is the pairing URL. Read it before
concluding that a step failed silently.

### Linux

```
journalctl -u pos-edge -n 50 -f
```

The unit sets no `StandardOutput`, because it does not need to: journald capturing a service's output
is systemd's own default. Nothing under `deploy/` sets `POS_EDGE_LOG_FILE` on Linux, and setting it
would only produce a second copy.

### Windows

```powershell
Get-Content C:\ProgramData\pos-edge\logs\pos-edge.log -Tail 50 -Wait
```

The installer points `POS_EDGE_LOG_FILE` at that path on the service's own environment key. A box
installed before ADR-0174 kept it at `C:\ProgramData\pos-edge\pos-edge.log` until the installer is
run again. Notes that matter when you are reading it:

* **It is rewritten at every start-up**, with the previous run kept beside it as `pos-edge.log.1`. So
  a crash loop leaves you the *last* run and the one before, and nothing older. Copy the file before
  restarting the service if you need to keep it.
* **It is capped per run** (8 MiB; 4 MiB for the print agent). A run that reaches the cap stops adding
  to the file and keeps logging to standard output. That is a disk-full guard, not a retention rule:
  the disk it would otherwise fill is the one holding `store.sqlite`.
* **`-Tail`, not Notepad.** `tracing` writes LF-only lines, which Notepad before Windows 10 1809
  renders as one long line, and the file can be megabytes.
* **The pairing code is deliberately not in it.** Neither is the sign-in, wrong-PIN and
  lockout stream (which names the device and never the person, here and in journald), and neither becomes durable if you raise `RUST_LOG` — the writer excludes those
  targets and pins the file at `info` ([ADR-0117](../../docs/adr/0117-a-headless-store-keeps-a-log.md)).
  The pairing URL goes to its own file instead:

  ```powershell
  Get-Content C:\ProgramData\pos-edge\data\pairing-url.txt   # in an elevated window
  ```

  Treat that file as a five-minute password: the code in it expires with `CODE_TTL`, is single-use,
  and the edge deletes the file the moment a device redeems it.

  It is the **first** device's code. For the second and every later one, a manager signed in on an
  already-paired till mints from the **Devices** screen — `POST /api/pair/codes`
  ([ADR-0118](../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md)), which needs no
  restart and no file. A restart stays the fallback for a store with no till paired yet, and it drops
  every till's live session.
* **It goes quiet when the service is not running.** `sc.exe query pos-edge` first; a service that
  never reached `RUNNING` may have written nothing at all.

### Break-glass: run it in the foreground

When the service will not start and the file says nothing, run the store in a console instead. It is
the same binary and the same code path — Linux and a Windows console run take the identical branch —
so what it prints is what the service would have logged:

```powershell
$env:POS_EDGE_CONFIG = 'C:\ProgramData\pos-edge\config.toml'
C:\ProgramData\pos-edge\pos-edge.exe
```

Three caveats, all of them the reason this is break-glass and not the procedure:

1. **Stop the service first.** Two processes on one `store.sqlite` is not a supported state.
2. It runs as **you**, not as the service account, so a permissions problem — the very thing you may
   be chasing — will not reproduce. Only an elevated window can open `data\` at all.
3. It uses the **rescue copy** at the root of the state directory, not `bin\current`. If the box has
   updated itself over the air, that is a different and older binary
   ([ADR-0055](../../docs/adr/0055-edge-ota-updater.md) Amendment 1).

**NSSM** is the other interim answer, and it is honestly the cheapest complete one for a store that
needs Windows service logging this week — but it is an unsigned, unversioned third-party binary this
repository does not verify (contrast [ADR-0047](../../docs/adr/0047-minisign-verification.md) for the edge
binary itself), and it takes over the exit-action semantics `crates/pos-edge/src/service.rs` depends
on, so the over-the-air restart path would need re-verifying against it.

## Configuration

Both platforms point `POS_EDGE_CONFIG` at a `config.toml` holding the bootstrap configuration
(`bind`, `store_id`, optionally `advertised_ip` or `public_origin`, and — for a store connected to a
cloud — `cloud_url`, plus `cloud_ca_file` when that cloud's certificate comes from a private CA). Everything else is the cloud-owned configuration the edge syncs and hot-reloads
at runtime ([ADR-0004](../../docs/adr/0004-cloud-owned-configuration.md)).

**`public_origin` is for a store whose devices are not on the edge's LAN** — a hosted placement
reached by hostname ([ADR-0111](../../docs/adr/0111-a-second-origin-may-address-the-edge.md)). Set
it and the pairing URL the edge writes at boot becomes `https://<host>/pair?code=NNNNNN` instead of
the raw-IP form; leave it unset and an in-store box mints exactly what it always did. Either way the
URL is read from the box rather than off a screen — see *Reading the log* — and the file it is written
to is deleted the moment a device redeems the code. It must be
`https` and the edge refuses to start otherwise: a pairing URL carries a code redeemed for a bearer
token, and one crossing a WAN in clear text is one given away.

With `cloud_url` set the edge serves the activation routes (`POST /api/activate`), keeps the device
credential in the OS credential store (Credential Manager on Windows, the kernel keyring on Linux —
[ADR-0086](../../docs/adr/0086-edge-keyvault-and-activation.md)), and — once activated — runs the
config-pull, heartbeat, and order-relay loops. **The device credential is all they need**
([ADR-0143](../../docs/adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)): the
cloud accepts it on `/sync` for the box's own store, with exactly `read_config`, `relay_orders`,
`publish_events` and `call_gateway` (the till's lookups, which always present the device credential,
[ADR-0214](../../docs/adr/0214-a-tills-external-lookup-is-one-catalogue-act.md)), and archiving the
device in the console revokes it. A store key still takes
precedence when one is set, read from the keyring (`sync_key`) or, as a headless bring-up override,
from `POS_EDGE_SYNC_KEY` (the unit's optional `/etc/pos-edge/env`, root-owned mode 0600 — never in
`config.toml`, never committed); a value there that starts with `#` is a leftover hint, not a key, and
is ignored. Without `cloud_url` the edge runs LAN-only, exactly as before.

**Publishing the store's events** needs no settings: the edge posts them to the cloud's
`/sync/stores/{store_id}/events` over HTTPS with its device credential, and the cloud refuses a batch
that names any other store (ADR-0143). The store trades either way, and its outbox holds every event
until the cloud has acknowledged it, which is also what happens while the cloud is down.

A deployment that runs NATS can publish there instead
([ADR-0087](../../docs/adr/0087-edge-relay-and-event-publish.md)): a `[nats]` section in
`config.toml` naming the `stream` and `subject` — which must match the cloud consumer's `stream` and
`filter_subject` — and the server URL in `POS_EDGE_NATS_URL`, from the same mode-0600 env file. The
URL is the field that would carry a credential, which is why it is not in `config.toml`. With both
set the edge publishes to NATS; with either missing, or an unusable URL, it publishes over HTTPS.

No installer writes the `[nats]` section: a store that is to use the bus gets it by hand
([ADR-0363](../../docs/adr/0363-events-reach-the-cloud-over-https-only-and-a-cell-runs-no-bus.md)). Both of its values are the **fleet's**, identical
on every store — `stream = "POS_FLEET"`, `subject = "pos.fleet.events"` ([ADR-0087](../../docs/adr/0087-edge-relay-and-event-publish.md)
Amendment 1). Per-store streams look tidier and do not work: `pos_cloud` binds one durable consumer
to one named stream, so it would ingest one store and ignore the rest.

The URL's shape is `tls://:<token>@<your cloud host>:4222`. The `tls://` scheme is what makes the
client require TLS — `nats://` connects in plaintext and a broker publishing `4222` refuses it — and
the token belongs in the userinfo exactly as shown, recovered on the cloud box with
`sudo sed -n 's/  token: //p' deploy/secrets/nats.conf`. It is one secret for the whole fleet, which
is why the console does not put it in the file for you.

**A store key, if you give the box one, needs two scopes**, `read_config` **and** `relay_orders`
([ADR-0087](../../docs/adr/0087-edge-relay-and-event-publish.md)): the first for config-pull and the
heartbeat, the second for the order relay, which pulls the store's cloud-placed orders and acks each
outcome. A key issued with `read_config` alone leaves the relay dark — the symptom is a repeated
`the cloud refused the order pull with status 403` in the edge log, every five seconds. Nothing else
is affected: the counter trades, config syncs, and the orders stay parked in the cloud until the
scope is granted. A box with no store key uses its device credential, which carries both; the event
link always presents the device credential, so a key never needs `publish_events` for the edge's
own sake.

### A cloud on a private CA: `cloud_ca_file`

The edge trusts the public roots it ships with (the Mozilla set), which covers a cloud on a public
certificate, the default `TLS_MODE`s. A cloud deployed with a certificate from the company's own CA
(`TLS_MODE=byo-cert`, [ADR-0090](../../docs/adr/0090-tls-postures.md)) is one none of them signed, so
every handshake fails until the box is told to trust that CA:

```toml
cloud_url     = "https://pos.internal.example"
cloud_ca_file = "/etc/pos-edge/cloud-ca.pem"   # PEM, one or more CERTIFICATE sections
```

The certificates in the file are trusted **as well as** the public roots, never instead of them, by
every client that dials `cloud_url`: activation, config-pull, heartbeat, the order relay, event
publish, archives and over-the-air updates. Name the CA's root, not the cloud's own certificate. A
box that is claimed rather than installed takes the same file as `pos-edge claim --cloud <url>
--cloud-ca-file <path>`, trusts it for the claim, and writes it into the `config.toml` it creates.
NATS, when configured, dials with its own client and does not read this key.

A file that cannot be used does not stop the box: it trades, trusts the public roots only, and says
why. The claim, which has nothing to trade, refuses to start instead.

| Line | What it means | What to do |
|---|---|---|
| `INFO trusting the cloud's private CA as well as the public roots` (`cloud_ca_file`, `roots`) | The file loaded, with that many certificates. | Nothing. |
| `ERROR cloud_ca_file is set but cannot be used, so only the public roots are trusted and a cloud on a private CA will fail its TLS handshake` (`cloud_ca_file`, `reason`) | The file is missing, unreadable, holds no certificate, or holds one that cannot be a root. The `reason` says which. | Fix the file and restart the service. |
| `ERROR activation failed: this box does not trust the cloud's certificate; if the cloud uses a private CA, name its root in cloud_ca_file` (`error`) | `/setup` was refused at the TLS handshake. `/setup` shows the same reason. | Set `cloud_ca_file` as above. If it is set, check that it is the CA that issued the cloud's certificate, or whether something on the network intercepts HTTPS. |
| `WARN activation failed: the cloud could not be reached` (`error`) | The cloud's name did not resolve, nothing accepted the connection, or it did not answer in time. | Check the box's internet connection and `cloud_url`. |
| `WARN activation failed` (`error`) | The cloud answered and refused, or the credential could not be kept. `/setup` says which. | Follow what `/setup` says. |

### The store-LAN key and intermediate (HTTPS on the store's network)

The store server makes its own P-256 key once and keeps it in the vault beside the device
credential (`store_lan_key`); only its public key ever leaves the machine
([ADR-0281](../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)). It
sends that public key with the activation code, and POS Cloud returns an intermediate certificate
valid for a year, which may sign only for private addresses and `.local` names, and the deployment's
root. Both are public and kept in `store-lan.json` in the state directory. Every six hours the store
server checks the file, and asks POS Cloud for a new intermediate over its device credential when
there is none, or 60 days remain: a box activated before this release, or claimed rather than
activated, gets one at its first check. From the intermediate it mints its own 90-day leaf for its
private LAN addresses and `<host>.local`, offline, and mints again when an address changes or 30
days remain. A failure at any step is logged and changes nothing: the store server serves HTTP as
before. A wiped vault means a new key; the store server sees that `store-lan.json` was issued for
another key and asks again.

**Serving HTTPS.** Once the store's `store_lan_tls` mode is `OFFERED` or `REQUIRED` (set in POS
Console, see the deploy runbook) and the store server holds a certificate, it opens its HTTPS port:
`https_bind` in `config.toml`, by default every interface on port 8443. It serves TLS 1.3 only, with
session resumption, so each device pays the full handshake once per connection. It logs
`serving HTTPS on the store LAN` with the port, and `minted this store server's HTTPS certificate`
with the names the leaf carries. It checks the mode every five seconds, and closes the port when
the mode goes back to `OFF`.

- **`OFFERED`**: HTTP serves everything as before. A device that trusts the root moves to HTTPS.
- **`REQUIRED`**, while the HTTPS port is open: HTTP serves only `/healthz`, `POST /api/pair`,
  `GET /api/pair/ca`, the activation routes and the till's own files. Every other request gets a
  `308` to HTTPS, with the reason `STORE_LAN_HTTPS_REQUIRED`.
- **`GET /api/pair/ca`** is always on HTTP, in every mode, and needs no token. It returns the root
  (PEM, `?format=der`, `?format=mobileconfig` for iOS), or `?format=json` with the mode, the HTTPS
  port and the fingerprint a person compares with the console's Devices screen.
- **Device counts.** Every heartbeat reports how many paired devices last used HTTP and HTTPS in
  the last day, so the console shows how many a move to `REQUIRED` would leave behind.

Open 8443/tcp to the store's devices in the machine's firewall, as for 8787. HTTPS names only the
machine's private addresses and `<host>.local`: a device must dial one of those, never `localhost`
or `127.0.0.1`.

For a demonstration or the `perf-gate`, `minimal-edge` serves HTTPS on loopback under a throwaway
root when `POS_EDGE_DEMO_HTTPS_BIND=127.0.0.1:<port>` is set. That root permits loopback; no real
store's does.

### `sign_in_idle_timeout_minutes` is deprecated

How long a signed-in till may sit unused before it asks for a PIN again is a setting of the store's
configuration now, `session.sign_in_idle_timeout_minutes`, written in the console's shared settings
([`docs/configuration.md`](../../docs/configuration.md),
[ADR-0160](../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
decision 6). The key in `config.toml` is still read, so a box that sets it keeps its window, but
only while the store's configuration sets none. Once the console sets one, the published window
applies from the next request and the key is ignored. Remove the key then.

| Line | What it means | What to do |
|---|---|---|
| `WARN config.toml sets sign_in_idle_timeout_minutes, which is deprecated, and it is the sign-in idle timeout in use` (`minutes`) | Logged at start-up when the file's value is the window in use. | Set `session.sign_in_idle_timeout_minutes` for the store in the console's shared settings, then remove the key. |

### `backup_interval_hours` is deprecated, except `0`

How many hours apart the store ships a sealed archive of its database off the box
([ADR-0124](../../docs/adr/0124-a-store-that-can-be-restored.md)) is a setting of the store's
configuration now, `backup.interval_hours`, from 1 to 168, written in the console's shared settings
([`docs/configuration.md`](../../docs/configuration.md),
[ADR-0160](../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
decision 6). A number in `config.toml` is still read, so a box that sets one keeps its interval, but
only while the store's configuration sets none. Once the console sets one, it applies from the next
archive and the number is ignored. Remove the key then. A box that sets neither archives once a day.

`backup_interval_hours = 0` is not deprecated. It is the one way to switch archiving off, for a box on
a metered link whose operator has arranged something else, and it wins: no published value switches
archiving off, and none switches it back on.

| Line | What it means | What to do |
|---|---|---|
| `WARN config.toml sets backup_interval_hours, which is deprecated, and it is the value in use because the store's configuration sets no backup.interval_hours` (`value`) | Logged when the archive loop starts, and when the interval changes, while the file's number is the interval in use. | Set `backup.interval_hours` for the store in the console's shared settings, then remove the key. |
| `INFO backup.interval_hours is set by the store's configuration, which overrides config.toml's deprecated backup_interval_hours` (`value`) | The published interval is in force, and the file's number is ignored. | Remove the key. |
| `INFO backup.interval_hours in force` (`value`, `from`) | The interval in force, in hours, and where it comes from. Logged when the archive loop starts and whenever the interval changes. | Nothing. |
| `WARN backup_interval_hours = 0: this store ships no off-box archive of its database, so a failed disk loses everything since the last one taken by hand` | Archiving is off in this box's file. Logged at every start. | Nothing, if that is intended. Otherwise remove the line, and the store archives at the interval its configuration sets, or once a day. |

### `font_size_dots` is deprecated

How large the edge draws a line a printer cannot print in its own characters
([ADR-0102](../../docs/adr/0102-printing-any-script.md)) is a setting of the store's configuration
now, `printing.font_size_dots`, from 16 to 48 printer dots per em, written in the console's shared
settings ([`docs/configuration.md`](../../docs/configuration.md),
[ADR-0160](../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
decision 6). The key in `config.toml` is still read, so a box that sets it keeps its size, but only
while the store's configuration sets none. Once the console sets one, it applies from the next print
and the key is ignored. Remove the key then. A box that sets neither draws at 24. A line the
printer's own character set covers prints in the printer's font either way.

| Line | What it means | What to do |
|---|---|---|
| `WARN config.toml sets font_size_dots, which is deprecated, and it is the value in use because the store's configuration sets no printing.font_size_dots` (`value`) | Logged at start-up, and at the first print after the size changes, while the file's size is the one in use. | Set `printing.font_size_dots` for the store in the console's shared settings, then remove the key. |
| `INFO printing.font_size_dots is set by the store's configuration, which overrides config.toml's deprecated font_size_dots` (`value`) | The published size is in force, and the file's is ignored. | Remove the key. |
| `INFO printing.font_size_dots in force` (`value`, `from`) | The size in force and where it comes from, at start-up and at the first print after it changes. Not logged on a box with no fonts, which draws nothing. | Nothing. |

### The clock is measured against a time server

Every fifteen minutes the edge asks a time server what time it is, over SNTP (outbound UDP 123), and
compares the answer with its own clock (roadmap-v3 PF4). The trading day is worked out from that
clock, so a box two minutes fast files a sale made just before the day's cutoff under the next day.
The edge only measures. It never sets the clock, which stays the operating system's job:
`systemd-timesyncd` on Linux, the Windows Time service on Windows.

```toml
sntp_server = "time.google.com"   # the default; a host name or an IP address, always port 123
```

Point it at the time server the shop's network already uses when outbound UDP 123 to the internet is
blocked. `sntp_server = ""` turns the measurement off, and the edge logs a warning at every start
saying so. The reading is on the till's **Devices** screen, under *Store server clock*, and in the log:

| Line | What it means | What to do |
|---|---|---|
| `WARN clock: this box's clock is off by more than the drift alarm` (`offset_ms`, `alarm_ms`) | The clock is more than two seconds fast (positive) or slow (negative). | Turn on automatic time. On Windows: Settings → Time & language → **Sync now**. On Linux: `timedatectl set-ntp true`. |
| `WARN clock: cannot measure this box's clock against the time server` | The server did not answer, or its answer could not be trusted. Logged once, until it answers again. | Check that outbound UDP 123 is allowed, or set `sntp_server` to one the network can reach. The store trades either way. |

## Printing: fonts, and the cable

Two deployment facts the store needs and the binary cannot supply.

### Install a font package, or the store prints ASCII only

A thermal printer renders text from a few hundred glyphs in its own firmware, which does not reach
Vietnamese and is nowhere near Japanese or Devanagari. So anything outside plain ASCII is **drawn by
the edge** and sent as an image ([ADR-0102](../../docs/adr/0102-printing-any-script.md)). That needs
fonts, and fonts are a deployment asset rather than framework code — embedding one would ship every
store megabytes it will never print and still not cover the next country.

| Script | Debian/Ubuntu package |
|---|---|
| Latin **and Vietnamese** | `fonts-dejavu-core` |
| Japanese, Chinese, Korean | `fonts-noto-cjk` |
| Devanagari (Hindi, Marathi, Nepali) | `fonts-noto-devanagari` |
| Thai | `fonts-noto-thai` |
| Arabic | `fonts-noto-arabic` |

```sh
sudo apt-get install -y fonts-dejavu-core        # the minimum for a Vietnamese store
```

On Windows the shipped fonts in `C:\Windows\Fonts` already cover Latin and Vietnamese; add a Noto
face to that directory for anything else.

The edge scans the platform's font directories by default and needs no configuration. Point it
somewhere else — a font kept with the application, say — with:

```toml
font_directories = ["/opt/pos-edge/fonts"]
```

How large a line is drawn is the store's `printing.font_size_dots` setting, 24 printer dots per em
unless the console sets 16 to 48; the file's `font_size_dots` is deprecated (see "`font_size_dots`
is deprecated" above).

Directories are scanned recursively, in order, and that order is the fallback order. Within a
directory the plain sans-serif families (DejaVu Sans, Noto Sans, Arial, Segoe UI, Tahoma, Liberation
Sans) are tried first, so ordinary text is not drawn in whatever display face happens to sort first.

**Only the scripts the store prints are kept.** Once the box has synced its menu, a face is loaded only
if it adds a character the store can put on paper: Latin and Vietnamese always, plus whatever the menu,
floor, stations, reasons and receipt header use. A Vietnamese shop on a Windows PC holds a few
megabytes of fonts rather than the 60 MB of CJK, Devanagari, Thai and Arabic faces `C:\Windows\Fonts`
offers. A box that has never synced keeps everything, as it cannot yet say what it prints. A new
script added to the menu later prints after the edge next restarts (an update restarts it); until then
the start-up line lists it under `cannot_print`.

**Check it worked.** The edge logs one line at start-up naming what it can print:

```
INFO printing fonts loaded faces=1 can_print=["Latin", "Vietnamese"] cannot_print=["Japanese", ...]
```

If the line says `no printing fonts found`, the store trades and prints only ASCII — every
Vietnamese ticket will be refused. That log line is the whole early warning; without it a missing
package first shows up as a kitchen ticket that never arrives during service.

### A USB or serial printer is a device path

Approve the printer in the console with its **connection** set to USB or Serial, and put the OS
device path in the address field rather than a host
([ADR-0103](../../docs/adr/0103-directly-attached-printers.md)):

| Connection | Address |
|---|---|
| Network | `192.168.1.50:9100` (bare host gets port 9100) |
| USB, Linux | `/dev/usb/lp0` |
| Serial, Linux | `/dev/ttyUSB0`, `/dev/ttyS0` |
| Serial, Windows | `\\.\COM3` |

Two Linux details:

- **The service user needs permission.** USB and serial nodes are owned by group `lp` (or `dialout`
  for some serial adapters). Without it every print is `Unavailable` and the log says the printer
  could not be reached, which reads like an unplugged cable.
  ```sh
  sudo usermod -aG lp pos    # the user pos-edge.service runs as
  ```
- **A serial printer needs its baud rate set outside the process.** USB printer-class devices have
  no baud rate and need nothing; serial ones do, and the edge does not set it (that would mean
  `termios` FFI for a legacy connection). Add it to the unit:
  ```ini
  ExecStartPre=/bin/stty -F /dev/ttyUSB0 19200 raw -echo
  ```
  Match the printer's own setting — 9600 and 19200 are the common ones, and it is usually printed on
  a self-test page the printer produces when you hold the feed button while powering it on.

**A cash drawer opens where the console says one is.** Tick **Cash drawer attached** on the
printer in the console's Devices page, then **Publish to this store**
([ADR-0165](../../docs/adr/0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md)). The till then opens the drawer on a cash payment, a paid in
or paid out, and a manager's no-sale opening. It opens
only over USB, because port 9100 has no authentication (`docs/architecture.md` §5), only through the
printer that serves the bill, and only when the edge writes that printer's bytes itself: a printer
behind a print agent keeps its drawer shut, and the till tells the cashier to use the key. Whether a
given drawer springs on its kick is a desk test (`docs/gate-register.md` P8).

## The print agent — for a store whose edge is not in the shop

A printer's last hop is a cable, and a cable is in a building. When the edge runs somewhere other
than that building ([ADR-0110](../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)), a
printer that is plugged into a terminal cannot be dialled from it — so the terminal claims the
rendered job instead and writes the bytes itself
([ADR-0112](../../docs/adr/0112-print-agents.md)).

**A store whose edge is in the shop needs none of this**, and should install none of it. That is not
a recommendation; it is what the design is for. A published printer that names no agent is opened by
the edge exactly as it always was.

### What has to be true before it prints

Four things, in this order, and skipping any one of them leaves an agent that runs and claims
nothing:

1. **A `TERMINAL` entry exists in the console** for this machine. Nothing discovers one — a terminal
   is not a printer announcing itself on the LAN — so an admin creates it, under **Devices →
   Terminals**, with the store chosen in the top bar.
2. **The printer's device entry names that terminal** as its agent, and the config is published.
   Under **Devices → Print agents**: pick the terminal beside the printer, then publish.
3. **This machine is paired with the store's edge**, which is what mints the device token below.
4. **A manager binds this device to the terminal entry**, signed in on the till that runs with this
   machine's pairing, under **Devices → This device**: pick the terminal, then **Bind**. On a PC
   that is POS Desktop, whose till window and print agent share one pairing. The binding is
   exclusive: one terminal, one machine, refused rather than promoted, because two machines holding
   one identity split a kitchen's tickets between them and nobody notices until service.

Until (4) the agent runs and is told, on every claim, that it answers for no print agent. That is the
honest state rather than a fault, and the log line says exactly that.

### A till's own receipt printer

A till can print its receipts, receipt copies and pre-bills at a printer of its own, in languages of
its own: the bar's bill at the bar
([ADR-0160](../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
decision 4). That takes (1), (3) and (4) above and nothing else, in a store whose edge is in the shop
too: no printer has to name the terminal and no agent has to be installed, because the edge writes
to the till's printer itself. Under **Devices → Terminals**, **Receipts** picks the printer and the
languages; publish; then bind the till's paired device to the terminal entry, as in (4): on the till,
under **Devices → This device**, signed in. A device bound to no terminal prints at the store's
receipt printer, as before, and every cash payment still opens the store's drawer.

### Linux

```sh
sudo install -d -o pos-agent -g pos-agent /var/lib/pos-print-agent
sudo install -m 0755 pos_print_agent /usr/local/bin/pos_print_agent
sudo tee /var/lib/pos-print-agent/print-agent.toml >/dev/null <<'TOML'
edge_url   = "https://store-01.example.com"     # or http://192.0.2.10:8787 on a shop LAN
state_path = "/var/lib/pos-print-agent/state.json"
TOML
sudo install -d -m 0750 /etc/pos-print-agent
printf 'POS_PRINT_AGENT_TOKEN=%s\n' "$TOKEN" | sudo tee /etc/pos-print-agent/env >/dev/null
sudo chmod 0600 /etc/pos-print-agent/env
sudo cp pos-print-agent.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now pos-print-agent
```

The token is **not** in the config file, deliberately: it is a credential, and the config sits beside
the state where whoever is diagnosing a printer will read it. Same split the edge makes for
`POS_EDGE_SYNC_KEY`.

**A store on HTTPS** ([ADR-0281](../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)).
Once the store's `store_lan_tls` node is `OFFERED` or `REQUIRED`, pin the store-LAN root at pairing,
while `edge_url` is still the store server's HTTP address. Read the root's fingerprint off POS
Console → Devices and run, with the same configuration and token as the service:

```bash
sudo -u pos-print-agent env POS_PRINT_AGENT_CONFIG=/etc/pos-print-agent/print-agent.toml \
  POS_PRINT_AGENT_TOKEN="$TOKEN" /usr/local/bin/pos_print_agent --pin-store-root "3F2A 9C01 …"
```

The agent downloads the root from `/api/pair/ca?format=der`, hashes it itself and keeps it only if
it matches what you typed (the short form or the full SHA-256). It logs `store_root_path` and
`store_root_sha256`: add both to the configuration and set `edge_url` to
`https://<store server>:8443`, then restart the service. From then on the agent trusts that root
alone, over TLS 1.3, and refuses to start if the file no longer hashes to the fingerprint. An agent
under POS Desktop will not need this: the app pins the root for it (its own pull request).

The unit puts the agent in the `lp` group and allows the three character-device classes a printer
uses. A network printer needs none of that; a `/dev/usb/lp0` one needs all of it.

### Windows

```powershell
powershell -ExecutionPolicy Bypass -File .\install-pos-print-agent.ps1 `
    -Binary .\pos_print_agent.exe -EdgeUrl https://store-01.example.com -DeviceToken <token>
```

`install-pos-print-agent.ps1` is generated from `dashboard/src/installers.mjs` and checked for drift
and for parse errors by CI, exactly as the edge's is. It sets the service's failure actions, which is
the half that is easiest to skip and the half that decides whether the terminal comes back after a
crash — and a crashed agent means a kitchen printing nothing while the till keeps reporting
`QUEUED_TO_AGENT`, because the queue is doing its job.

It also sets `POS_PRINT_AGENT_LOG_FILE`, so this process gets the log a service with no console
otherwise would not have — `C:\ProgramData\pos-print-agent\pos-print-agent.log`, on the same terms
as the edge's ([ADR-0117](../../docs/adr/0117-a-headless-store-keeps-a-log.md)). It carries no
credential: both the client and the configuration redact the device token.

**One caveat that matters more than the file does.** This binary has **no Service Control Manager
handshake** — no `service.rs`, no `windows-service` dependency — which is the `error 1053` failure
`crates/pos-edge/src/service.rs` documents at length. Until that is fixed the log file will be
*empty* on Windows, because the process never gets far enough to write to it, and the diagnosis is
`sc.exe query pos-print-agent` rather than the file. Linux is unaffected: `systemd` needs no
handshake, and journald captures the output.

### What it does not do

**No over-the-air updates.** The agent holds nothing that matters — one id per printer, so a
reinstall costs at most one duplicated ticket — so it has no update slots and no rollback. Upgrading
is replacing the binary and restarting. The edge's layout exists because a store's data does not
survive being reinstalled; this one's does not need to.
