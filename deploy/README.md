# Deploying a `pos_cloud` country cell

**Status** Accepted · **Owner** @maintainers-cloud · **Last reviewed** 2026-08-20

One country cell runs on **one VPS** as a Docker Compose stack ([ADR-0044](../docs/adr/0044-fork-and-deploy.md)).
This directory holds the deployment artifacts; the store-side service unit lives under
[`edge/`](edge/), and the edge container image for a hosted store under [`edge-image/`](edge-image/README.md). The end-to-end fork-to-UI runbook is P8e; this README documents the stack
itself so it is reviewable and operable on its own.

## Cells

A cell is named by a cell id (`vn1`, `jp1`), not a country
([ADR-0179](../docs/adr/0179-cells-the-directory-and-the-front-door.md)). Today this stack is the
only cell, which is that record's level 0, and needs nothing more. An optional `[cell]` section in
`cloud.toml` names it: id, country alias, home country, base URL and the country it runs in
([`docs/deploy-runbook.md`](../docs/deploy-runbook.md)); without one it is the cell `default`.
A cell's non-secret values live in [`cells/<cell>.env`](cells/example.env), one file per cell,
committed: its id, country alias, home country, base URL, the country it runs in, its canary rank,
and the country its off-box backups rest in (`BACKUP_COUNTRY`). Given those as `CELL_*` and
`BACKUP_COUNTRY`, `bootstrap.sh` writes the `[cell]` section once (an existing one is kept, and a
value the cloud would refuse is warned about and never fails the deploy), and `backup.sh` says where
each off-box backup rests, warning when that is not the cell's home country or is not recorded.
A cell in a multi-cell fleet also reads a minisign-signed cell directory from a file it re-reads
every five minutes, and redirects a request for a tenant homed in another cell there: `302` for a
browser, `307` for an API, never `301`, never a proxy. Decided but not built yet: one GitHub
Environment per cell, deployed as a matrix in canary order; the workflow change is drafted for the
owner to apply.
Levels 0 and 1 use only what runs below, with Caddy's per-host HTTP-01 certificates and the
registrar's plain DNS.

## What runs

Five containers, defined in [`compose.yml`](compose.yml):

| Service | Image | Role |
|---|---|---|
| `caddy` | the stock `caddy:2.8.4`, or built from [`caddy.Dockerfile`](caddy.Dockerfile) on `TLS_MODE=acme-dns01` | TLS ingress; terminates HTTPS and reverse-proxies to `pos_cloud` |
| `pos_cloud` | built from [`Dockerfile`](Dockerfile) | the cloud binary — ingest → rollups, `/v1` API, `/admin`, webhooks |
| `postgres` | `postgres:16.4-bookworm` | the event log, rollups, config tree, subjects ([ADR-0016](../docs/adr/0016-postgres-access.md)) |
| `nats` | `nats:2.10.20-alpine` | JetStream ingest feed ([ADR-0031](../docs/adr/0031-cloud-adapter-transports.md)); publishes `4222` with TLS **only** when the deployer opted in with `NATS_PUBLIC=1` ([ADR-0310](../docs/adr/0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md)) and `secrets/tls/` holds a certificate ([ADR-0089](../docs/adr/0089-edge-event-bus-transport.md)) |
| `garage` | `dxflrs/garage:v1.0.1` | object storage for menu images ([ADR-0031](../docs/adr/0031-cloud-adapter-transports.md)) |

Caddy faces the internet on 80/443 (HTTP only, with `443` bound to loopback, under
`TLS_MODE=external`), and `nats` faces it on `4222` only where the deployer opted in
(`NATS_PUBLIC=1`) and a certificate exists — the store→cloud event bus for a fleet on NATS, whose
port never opens without TLS. The four backends sit on an `internal`
Docker network with no egress except `pos_cloud`'s webhook deliveries. Each container caps
its log size and its memory/CPU/pids so one runaway service cannot starve the box — the four
backends fit ~1.4 GB, sized for a small VPS. A larger cell names its size: `CELL_SIZE=a` or `b` when
`bootstrap.sh` runs takes the memory, CPU and PostgreSQL settings in [`sizes/`](sizes/), and a later run keeps
them ([`capacity-and-reliability.md`](../docs/capacity-and-reliability.md) §2 says which size suits which fleet).

This lane runs **one** `pos_cloud` container a server. A cell that wants more than one server adds a second
([below](#a-second-server)), or runs on [Kubernetes](../k8s/README.md); never with `docker compose --scale`,
because the Caddyfile names one upstream. The background jobs run on one of the nodes at a time
([ADR-0309](../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)). The
optional `[job_lease]` table in `cloud.toml` (`heartbeat_secs` 5, `lease_secs` 20) tunes the leases;
[`capacity-and-reliability.md`](../docs/capacity-and-reliability.md) §10 says what it does.

## Secrets — generated on the box, never committed

`compose.yml` reads these files under `secrets/`, all git-ignored and **generated on the
server** by `bootstrap.sh` (P8b), never checked in and never returned to GitHub:

| File | Holds |
|---|---|
| `secrets/pos.env` | `POSTGRES_USER` / `POSTGRES_PASSWORD` / `POSTGRES_DB` |
| `secrets/cloud.toml` | `pos_cloud` config: `bind = "0.0.0.0:8080"`, `database_url` (with the postgres password, `host = "postgres"`), the one-time `admin_setup_token` (ADR-0045), optional `[nats]` |
| `secrets/nats.conf` | NATS JetStream + a token, plus TLS on the client port once `secrets/tls/` holds a certificate. Rewritten each run with the existing token carried across; a run that cannot read the token refuses rather than rotating it |
| `secrets/garage.toml` | Garage server config (`rpc_secret`, data/meta paths) |
| `secrets/caddy.env` | `TLS_MODE` / `DOMAIN` / `ACME_EMAIL` / `CF_DNS_API_TOKEN` / `TLS_RELOAD_SERVICES` — the TLS posture and hostname ([ADR-0090](../docs/adr/0090-tls-postures.md)) |
| `secrets/Caddyfile` | the generated Caddyfile for that posture, copied from [`Caddyfile.d/`](Caddyfile.d) |
| `secrets/tls/` | `fullchain.pem` + `privkey.pem` — the one certificate path every consumer reads |

`secrets/cloud.toml` **must be `chmod 600` and `chown 10001:10001`** — the `pos_cloud`
container runs as the non-root uid `10001`, and a `600` file readable only by root would be
invisible to it. `bootstrap.sh` sets both.

GitHub holds only the handful of values needed to *reach* the box and choose a TLS posture
(`VPS_HOST`, `DOMAIN`, `TLS_MODE`, `ACME_EMAIL`, `CF_DNS_API_TOKEN`) — never an application
secret. A leaked deploy token exposes the channel, not the database. The full inventory, and what
is deliberately *not* a repository secret, is in [`fork-checklist.md`](../docs/fork-checklist.md).

`bootstrap.sh` also writes a generated `.env` beside `compose.yml` — not a secret, just the port
publishes and image tags the posture implies, so a later `docker compose up -d` typed by hand
reproduces the same posture instead of reverting to the defaults.

## Keys — production does not run on the file keeper

Every vendor credential and gateway secret header is sealed under its tenant's own key, which is
stored only wrapped by the **environment key** ([ADR-0217](../docs/adr/0217-secrets-are-sealed-under-versioned-tenant-keys.md)).
`cloud.toml`'s `key_keeper` says where that key is kept:

| `key_keeper` | The environment key | Where |
|---|---|---|
| `file` (default) | `integration_secret` in `secrets/cloud.toml` | development and demonstrations **only** |
| `systemd-creds` | versioned keys sealed by `systemd-creds` to the host's TPM2 (or its root-only host key) | **production** |

**Production must not use the file keeper.** On the file keeper the key sits in a file anyone who
can read the box can copy, beside the database it protects, and it cannot be rotated. `pos_cloud`
logs a warning at every boot that runs on it. To run on `systemd-creds`:

1. As root, `deploy/cloud-keys.sh new` seals version 1 into `/etc/credstore.encrypted`. The key is
   32 random bytes from the kernel; nobody sees or types it.
2. Before every start, `deploy/cloud-keys.sh unseal` decrypts each version into
   `/run/pos-cloud/credentials` (tmpfs, readable by uid `10001` only). Run it as the
   `ExecStartPre` of the unit that brings the stack up.
3. Mount it into the container read-only and point the keeper at it, in a
   `compose.override.yml` beside `compose.yml`:
   `services: { pos_cloud: { volumes: ["/run/pos-cloud/credentials:/run/credentials/pos-cloud:ro"] } }`,
   and in `secrets/cloud.toml`: `key_keeper = "systemd-creds"` and
   `key_credentials_dir = "/run/credentials/pos-cloud"`. Keep `integration_secret`: a value sealed
   before tenant keys opens under it until the re-seal pass has moved it.
4. `pos_cloud` refuses to boot when the keeper is `systemd-creds` and no key can be read.

**Rotating.** `deploy/cloud-keys.sh new`, `unseal`, restart, then
`docker compose exec pos_cloud pos-cloud keys rotate --environment` re-wraps every tenant key under
the new version. A tenant's own key rotates with `pos-cloud keys rotate --tenant <id>`; the re-seal
pass (every 15 minutes) moves its values and retires the old version. `pos-cloud keys erase` makes
a tenant's secrets unreadable for good and needs the owner's approval reference
([`docs/architecture.md`](../docs/architecture.md), tenant keys). Never delete a sealed key file by
hand: what it wrapped would be lost.

## Your keys: status, the key bundle and rotation

Every key this deployment uses was generated on this host and belongs to whoever deployed it
([ADR-0280](../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)); the
repository ships none. These commands need no database. `secrets/cloud.toml` is mounted read-only
into `pos_cloud`, so the ones that read or change `secrets/` run in a one-off container with the
directory mounted (as root, so it can read every file; ownership is kept):

```bash
keys() { docker compose run --rm --no-deps --user 0 -v "$PWD/secrets:/work" -w /work \
  -e POS_CLOUD_CONFIG=/work/cloud.toml pos_cloud keys "$@"; }
```

- `keys status` lists the keys `cloud.toml` holds, by register number and fingerprint (never a
  value), with how each is kept and rotated, and names K21, the store-LAN root, which the database
  holds (its fingerprint is on the console's Keys and Devices screens).
- `keys bundle --out key-bundle-<date>.pkb cloud.toml pos.env nats.conf caddy.env` (add
  `backup.env`, `nats-ca/ca.key` and your rclone configuration where they exist, and `garage.toml` for a
  second server, which must know the object store's own secret) seals those files into one
  encrypted file in `secrets/` and writes a recovery sheet beside it. The **recovery passphrase is
  shown once** on the terminal and stored nowhere: write it on the sheet or keep it in your password
  manager, and copy the bundle off the host. Make a new bundle after every rotation.
- Add `--store-lan-root` once a store server has been activated: the bundle then also holds the
  deployment's store-LAN root (K21, ADR-0281) as `store-lan-root/v1/root.crt.pem` and
  `root.key.pem`, read from the database and opened with the environment key. It refuses while the
  deployment has made no root yet, so a bundle never seems to hold one it does not.
- On a new host, `keys bundle-open key-bundle-<date>.pkb --to restored/` asks for the passphrase
  and restores the files (mode 0600) under `secrets/restored/`. It never overwrites a file.
- `keys rotate table-token [--overlap-days 30]` gives `table_token_secret` (K8) a new random value
  and keeps the old one accepted for the overlap, so the QR codes on the tables keep working. Restart
  `pos_cloud`, print new table codes in the console within the overlap, then make a new bundle.

## TLS — four postures, chosen by `TLS_MODE`

`TLS_MODE` is explicit and nothing is inferred from the hostname
([ADR-0090](../docs/adr/0090-tls-postures.md)). Unset means `acme-http01`.

| `TLS_MODE` | Certificate from | Caddy image | Published | `secrets/tls/` filled by | `trusted_proxy_hops` |
|---|---|---|---|---|---|
| `acme-http01` (default) | ACME HTTP-01 / TLS-ALPN | stock | `80`, `443`, `443/udp` | [`tls-export.sh`](tls-export.sh) | 1 |
| `acme-dns01` | ACME DNS-01 via Cloudflare | [`caddy.Dockerfile`](caddy.Dockerfile) | `80`, `443`, `443/udp` | [`tls-export.sh`](tls-export.sh) | 1 |
| `byo-cert` | the files the operator installed | stock | `80`, `443`, `443/udp` | the operator | 1 |
| `external` | nothing on this box | stock | HTTP only; `443` on loopback | nobody | **2** |

Each mode is a committed file under [`Caddyfile.d/`](Caddyfile.d) that imports one shared
`site.caddy`; `bootstrap.sh` installs the selected one as `secrets/Caddyfile`. Nothing overwrites
a version-controlled file, and the posture is recorded in `secrets/caddy.env` so the box can be
asked which one it is in.

Two rules hold in every mode. Cloudflare **"Flexible" SSL is forbidden** — the origin is always
real TLS ([ADR-0023](../docs/adr/0023-tenant-hostname-and-slug.md)). And a mode's inputs are
**checked and refused**, never downgraded: `acme-dns01` without `CF_DNS_API_TOKEN` stops the
bootstrap rather than falling back to a challenge that cannot answer for a DNS-only record.

`secrets/tls/` is the single certificate path. On the two ACME modes,
[`tls-export.sh`](tls-export.sh) republishes Caddy's certificate there — reading it *through* the
container, refusing to guess when the ACME-directory glob is not unique, writing only on a real
change, and `SIGHUP`-ing whatever `TLS_RELOAD_SERVICES` names. Run it from cron; the line is in
the [deploy runbook](../docs/deploy-runbook.md).

## Bootstrap and bring-up

**Check the box first.** [`doctor.sh`](doctor.sh) is read-only: it checks Docker and the Compose
plugin, memory, disk, the clock, root or passwordless sudo, that `DOMAIN` is a bare host name that
resolves to this box, the inputs the chosen `TLS_MODE` needs, and that `:80`/`:443` are free for
Caddy. Every problem is printed with the fix, and it exits non-zero while any remains. It takes the
same environment as `bootstrap.sh`, so the command that passes it is the one to run next:

```
DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com ./doctor.sh
```

[`bootstrap.sh`](bootstrap.sh) generates `secrets/*` on the box and brings the stack up. It
is idempotent — an existing *generated* secret is kept, never rotated — so it is safe to re-run.
Only the reach-the-box and TLS values come from outside, in the environment:

```
DOMAIN=cloud.example.com TLS_MODE=acme-dns01 ACME_EMAIL=ops@example.com \
  CF_DNS_API_TOKEN=xxxx ./bootstrap.sh
```

With no purchased domain, the default posture and the sslip.io hostname are enough:

```
DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com ./bootstrap.sh
```

`TLS_MODE` and `DOMAIN` are *supplied configuration*, not generated secrets, so a re-run **with
them in the environment rewrites `secrets/caddy.env`** — changing the posture or the hostname and
redeploying takes effect. A re-run with no environment keeps what the box already has.

It prints a **one-time super-admin setup token** once (also written as `admin_setup_token` in
`secrets/cloud.toml`), with the address to use it at: open `https://<DOMAIN>/setup` in a browser,
paste the token and choose a password. The console shows the TOTP enrolment once; sign in at
`https://<DOMAIN>/login`. Behind the page is `POST /admin/setup`, which then 409s
([ADR-0045](../docs/adr/0045-first-boot-admin-enrolment.md)).
Set `POS_BOOTSTRAP_NO_UP=1` to generate secrets without starting the stack, or
`POS_BOOTSTRAP_NO_BUILD=1` (with `POS_CLOUD_IMAGE`/`CADDY_IMAGE`) to run prebuilt images
without rebuilding — the mode the deploy workflow uses.

## Deploy workflow and the reset break-glass

[`.github/workflows/deploy.yml`](../.github/workflows/deploy.yml) (manual `workflow_dispatch`)
builds both images in CI, ships them over the existing SSH channel (no registry), and runs
`bootstrap.sh` on the box. It runs in the `production` GitHub Environment — **configure that
Environment with a required reviewer**, so every deploy, and the break-glass in particular,
is approved by a second human. The 4–6 GitHub secrets it needs (`VPS_HOST`, `VPS_USER`,
`VPS_SSH_KEY`, `VPS_KNOWN_HOSTS`, `DOMAIN`, `TLS_MODE`, `ACME_EMAIL`, `CF_DNS_API_TOKEN`) are the
only values that cross the repo boundary; none is an application secret. `TLS_MODE` also decides
which Caddy image CI builds — the plugin build happens only for `acme-dns01`.

Running it with `reset_admin=true` invokes [`reset-admin.sh`](reset-admin.sh) after bring-up,
which clears the super-admin and every session (`DELETE FROM super_admin; DELETE FROM
admin_sessions;`) so a locked-out operator can re-enrol at `https://<DOMAIN>/setup`. Reset lives here,
not in the app, so no reset flag ever rides in the container's environment.

A rollback is re-running the workflow at an older commit — its image tag names a specific
build, and the app container is stateless; all durable state lives in the `postgres` /
`garage` / `nats` volumes. Backups and the weekly restore drill (P8d) are the durability half.

## Backups and restore

Durability has four unequal classes ([ADR-0046](../docs/adr/0046-backups-and-restore.md)), because
not all data is worth the same recovery point:

1. **Continuous WAL and a daily base backup** ([ADR-0388](../docs/adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md)):
   the scripts in [`recovery/`](recovery). Off until it is set up once, below. With it, a lost server loses
   at most a few minutes and recovers with one command.
2. **Daily cloud-database dump** — [`backup.sh`](backup.sh) streams a compressed `pg_dump` and, if
   `RCLONE_REMOTE` is set in `secrets/backup.env`, copies it to the off-box tier, warning when that remote is
   not an encrypted one. It is the copy that loads into another version of PostgreSQL. A backup on the
   database's own box is not a backup.
3. **Garage's objects** — menu images, the stores' sealed archives and the months of events the database no
   longer keeps, every ten minutes with continuous backup.
4. **The `.pre-update` snapshot** — the deploy workflow runs `backup.sh --label pre-update` before a
   new image comes up, so a bad release rolls straight back to a known-good database.

[`restore-drill.sh`](restore-drill.sh) is the proof the backups are real: it dumps the live database,
restores it into a throwaway one, and reconciles every table's row count against the source — a
silently unrestorable backup fails it. It runs for real each night against a service Postgres in
[`nightly.yml`](../.github/workflows/nightly.yml)'s `restore-drill` job, and can be pointed at the box
(a reachable `PGHOST`) for the weekly drill on production data. The store-backup half of the drill is
edge WAL shipping (P9, spike A4) and joins when that lands.

### A second server

One server loses at most a few minutes with the copies below. A second one ([ADR-0389](../docs/adr/0389-a-server-joins-a-cell-with-one-command.md))
has every write on its disk before the write is answered, serves visitors beside the first, and takes over in
seconds when a person says so. Both must be in one provider's private network, which you state that you trust:
what the servers say to each other there is not encrypted. The cell's certificate must come from `acme-dns01`
or `byo-cert`, since a name with two addresses cannot use `acme-http01`.

1. On the first server: `PRIVATE_NETWORK_TRUSTED=1 ./server.sh share <its private address>`. PostgreSQL
   restarts once. Make a new key bundle, with `garage.toml` in it.
2. On the new server, with Docker, a copy of this repository's `deploy/` and the bundle, run the line that
   `share` printed. It asks for the bundle's passphrase and does the rest: it copies the database, follows it,
   takes a copy of the objects, and serves.
3. Add the new server's public address to the cell's name in DNS, beside the first.

| What happened | What you do |
|---|---|
| The standby is gone | Nothing if it comes back. The console reads and refuses changes, stores sell on. For longer: `./server.sh alone` on the master |
| The master is gone | Switch it off at the provider, then `./server.sh take-over --old-server-is-off` on the standby |
| The old one comes back | It stops by itself. `./server.sh rejoin` on it makes it the standby |
| An upgrade | The standby first; `./server.sh take-over` on it; then `rejoin` on the other, and upgrade that |
| One server is enough again | `./server.sh leave` on the standby |

`./server.sh status` says what each is. [`tests/servers.sh`](tests/servers.sh) does all of this under a flow of
sales, with Docker, in about seven minutes.

### Continuous backup

Set up once, on the server, as the user who runs Docker there:

1. Install `rclone` and make a **`crypt` remote** over storage at another provider in the same country
   ([ADR-0276](../docs/adr/0276-pos-cloud-encrypts-at-rest-its-backups-before-they-leave-and-its-bus-always.md)):
   `rclone config`, first the storage, then a remote of type `crypt` over it, letting rclone make the password
   and the salt. **Keep both away from this server as well**: put the rclone configuration in the key bundle
   (above) and the bundle somewhere else. Without them the copies cannot be read by anybody.
2. Write `secrets/backup.env`, mode 600: `RCLONE_REMOTE=<the crypt remote>:<folder>`, and
   `BACKUP_HEARTBEAT_URL=<address>` of a service that alerts when it stops being called.
3. `./recovery/install.sh`. It refuses a remote that is not encrypted, takes the first base backup and writes
   `/etc/cron.d/pos-cloud-recovery`. Nothing else is to be done; the console alerts when a copy falls behind.

| Script | When | What |
|---|---|---|
| `recovery/ship-wal.sh` | each minute | sends the log, reads it back, and only then deletes it here |
| `recovery/objects.sh` | every ten minutes | sends the object store: pictures, the stores' archives, old months of events |
| `recovery/check.sh` | each minute | says whether the copies keep up: the console alert, and the heartbeat |
| `recovery/base-backup.sh` | each day | the whole database, read back; then deletes the copies no longer needed |
| `recovery/drill.sh` | each week | recovers beside the running database and compares every table |
| `recovery/restore.sh` | after a loss | recovers onto an empty server, to the newest minute or `--at` a time |

The settings, with their defaults, are listed at the top of [`recovery/lib.sh`](recovery/lib.sh). To recover, follow
"After the server is lost" in the [deploy runbook](../docs/deploy-runbook.md). [`tests/recovery.sh`](tests/recovery.sh)
loses a server under a flow of sales and recovers it, with Docker and rclone, in about five minutes.

> This environment has no Docker daemon, so these artifacts are validated by YAML/`bash -n`
> parsing, the `actions-pinned` gate, and review (the nightly `restore-drill` job exercises the
> restore path for real on its own schedule). The true end-to-end check is the P8 exit: a human
> forks, sets the secrets, runs the workflow, and reaches the admin UI.
