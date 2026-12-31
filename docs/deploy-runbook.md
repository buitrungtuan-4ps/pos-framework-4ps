# Fork-to-UI deploy runbook

**Status** Accepted · **Owner** @maintainers-cloud · **Last reviewed** 2026-08-20

How someone forks this repository and reaches a live admin UI, with **no command typed on the
server** ([ADR-0044](adr/0044-fork-and-deploy.md)). The target is ~15 minutes: set a handful of
secrets, run one workflow, enrol yourself. The details of each artifact are in
[`deploy/README.md`](../deploy/README.md); this is the ordered checklist. For the full inventory of
what a fork configures — all 13 repository secrets, and the per-store values that are deliberately
*not* repository secrets — see [`fork-checklist.md`](fork-checklist.md).

> **Fastest test path (no domain).** One Ubuntu VPS with Docker + a public IP is all you need. Set 6
> GitHub Actions secrets — `VPS_HOST`, `VPS_USER`, `VPS_SSH_KEY`, `VPS_KNOWN_HOSTS`, `ACME_EMAIL`, and
> `DOMAIN=<vps-ip-with-dashes>.sslip.io` (e.g. `203-0-113-9.sslip.io`, which resolves to your IP for
> free so you still get real HTTPS). Leave `TLS_MODE` and `CF_DNS_API_TOKEN` unset — unset `TLS_MODE`
> means `acme-http01`, which is exactly what sslip.io wants. Add a `production` Environment
> with yourself as required reviewer. Then **Actions → deploy → Run workflow**. Everything else below
> is the with-a-domain and day-two detail. This deploys the **cloud** tier only; the store tier
> (`pos_edge`) runs in the shop — see [Start from zero](guides/start-from-zero.md).

## 0. What you need first

- A **VPS** (~1.5 GB RAM is enough for the four backends) reachable over SSH, with Docker and the
  Compose plugin installed.
- Either a **domain** you control through Cloudflare, or nothing — in which case you will use the
  `<vps-ip>.sslip.io` fallback and skip the Cloudflare steps.
- A place for **off-box backups** (any rclone remote): object storage, another host, a personal
  drive. Optional for a first bring-up, required before you trust the cell with real data
  ([ADR-0046](adr/0046-backups-and-restore.md)).

**Check the box before the first deploy** (two minutes, optional, and the cheapest way to avoid a red
run). [`deploy/doctor.sh`](../deploy/doctor.sh) is read-only and names the fix for each problem:
Docker or the Compose plugin missing, too little memory or disk, a `DOMAIN` that is a URL or does not
resolve to the box, a `TLS_MODE` without its inputs, something else already on `:80`/`:443`.

```bash
scp deploy/doctor.sh <VPS_USER>@<VPS_HOST>:
ssh <VPS_USER>@<VPS_HOST> 'DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com ./doctor.sh'
```

After a deploy it is on the box beside `bootstrap.sh`; run it there first when a deploy fails.

> **Four TLS postures, chosen by `TLS_MODE`** ([ADR-0090](adr/0090-tls-postures.md)). Set it
> explicitly; nothing is inferred from the hostname, and an unset value means `acme-http01`.
>
> | `TLS_MODE` | Use it when | Also needs | Caddy image |
> |---|---|---|---|
> | `acme-http01` (default) | sslip.io, or any domain whose A record points at the box and whose `:80` is reachable | `ACME_EMAIL` | stock |
> | `acme-dns01` | a Cloudflare-managed domain, grey-clouded, with no inbound `:80` to ACME | `ACME_EMAIL`, `CF_DNS_API_TOKEN` | custom (plugin build) |
> | `byo-cert` | you already have a certificate — a wildcard, or one from an internal CA — and want no ACME | `secrets/tls/{fullchain,privkey}.pem` on the box | stock |
> | `external` | your own load balancer, ingress, or tunnel already terminates TLS | an upstream terminator that sets `X-Forwarded-*` | stock |
>
> A mode's inputs are **checked and refused**, never quietly downgraded: `acme-dns01` with an empty
> `CF_DNS_API_TOKEN` stops the bootstrap. That used to fall through to HTTP-01, which cannot answer a
> challenge for a DNS-only record — so the cell simply had no certificate, and the log said HTTP-01
> was chosen on purpose.

## 1. Cloudflare (skip if using sslip.io)

The cell's own host follows the same rule as tenant hostnames — **redirect, never proxy, and never
Flexible** ([ADR-0023](adr/0023-tenant-hostname-and-slug.md)):

1. Create an **A record** for your host pointing at the VPS IP, and leave it **grey-clouded**
   (DNS-only). Caddy issues the certificate over DNS-01, so nothing inbound on `:80` has to reach
   ACME and the origin is never proxied.
2. If you ever orange-cloud a record, its SSL mode **must be Full (strict)** — Cloudflare's
   "Flexible" mode serves the browser HTTPS while fetching your origin over plaintext, a downgrade
   the padlock hides. It is forbidden here; Caddy always terminates real TLS.
3. Create a **scoped API token**: `Zone → DNS → Edit` on that one zone, nothing wider. This is
   `CF_DNS_API_TOKEN`.

## 2. GitHub secrets and the production Environment

Set these repository **secrets** — the only values that ever leave the repo boundary, and none is an
application secret (the box mints those itself, [ADR-0044](adr/0044-fork-and-deploy.md)):

| Secret | What |
|---|---|
| `VPS_HOST` | host or IP to SSH to |
| `VPS_USER` | SSH user: **root, or a non-root user with passwordless `sudo`**. Not a sudo-less one — `bootstrap.sh` chowns `secrets/cloud.toml` to the app container's uid so it can read its own config, and from that point on needs root or `sudo -n` to touch the file again. Without either, the chown itself fails (the app cannot read its config), and the three reconciles that follow — `trusted_proxy_hops`, `table_token_secret`, the Garage `[artifacts]` block — each degrade to a `warn`. Every one of those is a `warn` rather than a failure on purpose, so the symptom is a box that boots with features quietly off, not a red deploy |
| `VPS_SSH_KEY` | that user's private key (PEM) |
| `VPS_KNOWN_HOSTS` | the box's SSH host key(s) — `ssh-keyscan <host>` (add `-p <port>` for a non-default port) — so the deploy is not trust-on-first-use |
| `DOMAIN` | your host (or `<vps-ip>.sslip.io`) |
| `TLS_MODE` | the TLS posture: `acme-http01` (the default when unset) · `acme-dns01` · `byo-cert` · `external` ([ADR-0090](adr/0090-tls-postures.md)) |
| `ACME_EMAIL` | contact address for the certificate (required by the two `acme-*` modes) |
| `CF_DNS_API_TOKEN` | the scoped Cloudflare token — **required by `acme-dns01`, unused by every other mode** |
| `VPS_PORT` | SSH port, if not 22 (optional; defaults to 22 when unset or empty) |

> `RCLONE_REMOTE` used to be listed here as a repository secret. It is **not** one — no workflow reads
> it. It is a line in `deploy/secrets/backup.env` on the box, read by the recovery scripts and [`deploy/backup.sh`](../deploy/backup.sh) when
> it ships a dump off-box. Setting it as a GitHub secret does nothing and leaves the off-box backup
> tier silently disabled, which is the worst place for a silent no-op. See
> [`fork-checklist.md`](fork-checklist.md) for the full list of what is and is not a repository secret.

Then configure a GitHub **Environment named `production`** with a **required reviewer**. Every deploy
runs in it, so the reviewer is the second human the admin break-glass needs
([ADR-0045](adr/0045-first-boot-admin-enrolment.md)); without the reviewer, `reset_admin` is a
single-actor action.

## 3. Run the deploy

Actions → **deploy** → *Run workflow* (leave `reset_admin` off). It builds the images, ships them
over SSH, and runs [`bootstrap.sh`](../deploy/bootstrap.sh) on the box, which generates every internal
secret locally and brings the stack up. The run's log prints a **one-time super-admin setup token**
once — copy it.

The last step polls `/health` from inside the compose network until `pos_cloud` answers, for up to
two minutes. This is the step that distinguishes a deploy from a green tick: Compose printing
`Started` only means the process was spawned, and the cloud's boot refusals — a missing
`internal_shared_secret` ([ADR-0097](adr/0097-internal-route-authentication.md)), an archive window that is
not below the subject window ([ADR-0124](adr/0124-a-store-that-can-be-restored.md)) — happen after
that point. If the run fails here, the log carries `docker compose ps` and the last 120 lines from
`pos_cloud`; the refusal names the key to fix in `deploy/secrets/cloud.toml`.

## 4. Enrol yourself

Open `https://<your DOMAIN>/setup` in a browser — Caddy has a real certificate by now. Paste the token
from the run log, choose a passphrase (12 to 128 characters) and press the button. The page shows an
`otpauth://` URI and its secret **once** — add it to your authenticator app. That is your TOTP second
factor. The setup route now refuses further enrolments (`409`), so the token is spent. Sign in at
`https://<your DOMAIN>/login` with the passphrase and a current code.

Without a browser, the page's request is:

```
curl -X POST https://<your DOMAIN>/admin/setup \
  -H 'content-type: application/json' \
  -d '{"setup_token":"<the token from the run log>","password":"<a strong passphrase, 12 to 128 characters>"}'
```

## 5. Day-two

- **Redeploy / upgrade**: bump the images in `deploy/compose.yml` (or land new code) and re-run the
  workflow. It snapshots the database first (`.pre-update`) and keeps every existing secret.
- **Rollback**: re-run the workflow from an older commit — its image tag names a specific build, and
  the app container is stateless.
- **Lost your authenticator**: re-run the workflow with **`reset_admin=true`** (the reviewer must
  approve). It clears the super-admin and all sessions; enrol again from step 4 with the token now in
  `secrets/cloud.toml` on the box.
- **OTA release artifacts**: nothing to do. `bootstrap.sh` creates the Garage layout, the
  `pos-artifacts` bucket and an S3 key on every deploy, and appends them to `secrets/cloud.toml` as
  `[artifacts]` ([ADR-0088](adr/0088-ota-artifact-hosting.md)). Garage mints its own keys — that is
  the one secret here captured rather than generated — but the capture is scripted, not a step for a
  person. Watch the bootstrap log for `create garage artifact credentials`; a `warn` there means the
  block was not written and the artifact route stays off, which affects only OTA.
- **Limit where webhooks may go** ([ADR-0287](adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)).
  By default a tenant may register a webhook for any public HTTPS host (private and internal
  addresses are always refused). To allow only your partners, list their hosts at the top of
  `secrets/cloud.toml`, above the first `[section]`, and restart `pos_cloud`:

  ```toml
  webhook_allowed_hosts = ["hooks.partner-a.example", "*.partner-b.example"]
  ```

  `*.partner-b.example` covers its subdomains, not `partner-b.example` itself. A malformed entry
  stops the boot. Registration of another host answers `400 WEBHOOK_HOST_NOT_ALLOWED`; an endpoint
  already registered for a host you remove is skipped (its cursor kept) until the host is listed
  again or the endpoint deleted.
- **Alerts by email** ([ADR-0282](adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)).
  Add your own SMTP server to `secrets/cloud.toml` on the box and restart `pos_cloud`:

  ```toml
  [alert_email]
  smtp_host = "smtp.example.com"   # as its certificate names it
  smtp_port = 465                  # 465 for tls = "implicit" (the default), 587 for "starttls"
  tls = "implicit"                 # there is no plain mode
  username = "alerts@example.com"  # optional; with password, both or neither
  password = "…"                   # yours alone; never logged, never shown
  from = "POS Cloud <alerts@example.com>"
  to = ["ops@example.com"]         # 1 to 10 addresses
  ```

  Every newly-opened alert batch is one email, beside the webhook if that is armed too. The boot log
  says `alert email channel armed`; a failed delivery shows in the alert evaluator's health. **To
  rotate the password:** change it at your mail provider, put the new one in `cloud.toml`, restart
  `pos_cloud`. Stores keep selling through the restart.
- **How the rollup projector runs** ([ADR-0305](adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)).
  Events are counted within about a quarter of a second of arriving (ADR-0385); `projector_interval_secs`
  (default 30) sets how often every store is swept besides, which catches a store whose pass failed. `[projector]` in
  `secrets/cloud.toml` sets `concurrency`, how many stores a pass projects at once (default 8, from
  1 to 64), and `kept_days`, how many business days each store's settled bills and orders are kept
  so a later void can take them back (default 7, from 1 to 366, counted back from the store's newest
  day). A cell serves one country, so a country that needs other values sets them in its cell's
  file. The boot log says `rollup projector started` with all three.
- **How large the cell is.** `CELL_SIZE=small|a|b ./bootstrap.sh` in `deploy/` on the box, then
  `docker compose up -d`, sets the memory and CPU of PostgreSQL and `pos_cloud` from `deploy/sizes/`
  ([`capacity-and-reliability.md`](capacity-and-reliability.md) §2). The choice is recorded in `.env` and kept
  by every later run and deploy. Changing it restarts both containers: the console and QR ordering stop for
  under a minute, and stores keep selling.
- **How many database connections, and how long anything waits on them.** `[database]` in
  `secrets/cloud.toml`, each optional: `request_connections` (16) and `job_connections` (12) are two pools,
  so a busy job never leaves a request without a connection; `wait_secs` (10) is how long either waits for
  one before it fails, a request with `503`; `request_statement_secs` (30) and `job_statement_secs` (900)
  are when PostgreSQL ends one statement. Raise `request_statement_secs` if a report answers `503` with
  `statement timeout` in PostgreSQL's log. Every node opens up to the two together, so keep nodes × both
  below PostgreSQL's `max_connections` (100 unless set). The migration at start waits as long as it needs.
- **How fast e-invoices are submitted** ([ADR-0241](adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)).
  `submissions_at_once` under `[einvoice]` in `secrets/cloud.toml` (default 8, from 1 to 64) sets how
  many invoices of one e-invoice connection are with the provider at the same time. Lower it when the
  provider limits how fast it may be asked. At 300 ms an answer, 8 at once is about 26 invoices a second.
- **How long a person who has left keeps their name** is not in `cloud.toml`: each tenant sets
  `people.archived_kept_days` in the console, and the daily `people_retention` sweep masks past it (ADR-0362).
- **How long operational records are kept** ([ADR-0282](adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)).
  `operational_retention_days` in `secrets/cloud.toml` (default 90, from 7 to 3650): a daily sweep
  deletes alerts resolved earlier than that and console sessions that expired earlier than that,
  which carry each sign-in's IP address and user agent, and guest QR order progress
  (`qr_order_progress`, ids and times only) unchanged for as long (ADR-0317), and queued orders
  ([ADR-0367](adr/0367-a-queued-orders-content-is-dropped-once-the-store-has-answered.md)). An order's content is
  dropped as soon as its store answers. One still waiting after the window goes too, and raises the
  `orders_unserved` alert for its store. A delivery vendor's or partner's order expires long before that
  ([ADR-0377](adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)); the `orders_expired`
  alert counts them by store, with the refusals no vendor took. Container logs are capped by `LOG_MAX_SIZE`
  (default `10m`) and `LOG_MAX_FILES` (default `3`) in the deployment's `.env`. The audit trail is
  not swept: its retention is the ISMS owner's decision.
- **How long events stay in PostgreSQL, and their archive** ([ADR-0308](adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)).
  The cloud keeps this month's and the next `partitions_ahead` months' partitions of `events` (default
  2; `[event_archive] partitions_ahead = 0` turns that off). Archiving is off until
  `[event_archive] enabled = true` and an `[artifacts]` object store are both set, and even then it
  does nothing until a policy row says how long: one row per scope in the cell database's
  `event_retention_policies` (both keys empty for the cell, `country_code` for a country,
  `tenant_id` for a tenant, both for a tenant in a country), with `hot_months` (1–240) and
  `archive_keep_months` (1–1200), each optional. A store takes the longest value among the rows that
  apply to it. With no `hot_months`, nothing leaves PostgreSQL; with no `archive_keep_months`, an
  archive is never deleted. The legal periods per country are legal's to set: the ADR lists the
  candidates, none of them a default. Until the console route lands, write a row with SQL, for
  example `INSERT INTO event_retention_policies (country_code, hot_months, updated_time_ms,
  updated_by) VALUES ('VN', 24, <unix ms>, '<who>');`. A month leaves only once every store is past
  its hot months and its edge's `event_log_days`. It is written under `events/v1/` as gzip JSON
  Lines with a SHA-256 manifest, read back, recorded in `event_archive_runs`, and only then dropped.
  The job's health is `event_archive`. **To bring a month back:** `pos-cloud events restore 2031-01
  2031-03-31` on the cloud host, with the server's `POS_CLOUD_CONFIG`. It appends the month again and
  keeps it hot until that date. The parts can also be read in place with any tool that reads gzip
  JSON Lines.
- **The guest QR page's limits** ([ADR-0316](adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)).
  The `[guest_qr]` table in `secrets/cloud.toml`: `menu_cache_entries` (default 1,024, from 0 to
  100,000) is how many built guest menus each replica keeps; past it the oldest goes, and `0`
  builds every read. `table_limit` ([ADR-0317](adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
  decision 6) is where each table's order and read counters live: `"process"` (the default) keeps
  them in each replica's memory, exact and right for one replica; `"shared"` keeps them in
  PostgreSQL (`qr_table_counts`, two rows per table) at one read and one write per counted
  request. **Any deployment running more than one `pos_cloud` replica sets `"shared"`**, or each
  table gets its limit once per replica. `status_streams_max` (default 2,000, from 0 to 100,000)
  is how many guest order status streams each replica holds open in all (ADR-0317 decision 5);
  past it, or past a store's `qr.status_streams_per_store` on that replica, a guest's page reads
  the status every `qr.status_poll_secs` instead, and `0` turns streams off. The per-store bound
  is per replica: a crashed replica's streams cannot hold a shared count. What a store decides (how often its page re-reads the
  menu, its read budget, its order limit, whether a sold-out dish is shown) is its published `qr`
  settings, not this file.
- **The guest page on a host of its own** (before a pilot; [ADR-0283](adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
  decision 1, security finding G1). Point a second DNS name you own at the box, such as
  `order.example.com`, and re-run the workflow with `GUEST_DOMAIN` set to it (beside `DOMAIN`).
  `bootstrap.sh` records it in `secrets/caddy.env`, Caddy answers for it with a certificate of its
  own (with `byo-cert`, the certificate must cover both names), and `guest_host` in
  `secrets/cloud.toml` tells `pos_cloud` to serve only `/qr/*`, `/v1/qr/*` and `/health` there.
  On the console's host `/qr/` then redirects to the guest host, keeping the table token, so codes
  already printed keep working; new codes print with the guest host. The bootstrap log says
  `set    cloud.toml guest_host = …`.
  With `TLS_MODE=external`, the Caddy here already answers every host on `:80`; the proxy in front
  that terminates TLS must route the guest host to this box too and hold a certificate for it.
- **Fetching a release from the console**: a `[release_source]` block in `secrets/cloud.toml` gives
  the Ota screen a button that pulls the signed pair straight from the release that published it,
  instead of an operator moving six files by hand
  ([ADR-0088](adr/0088-ota-artifact-hosting.md) Amendment 4, `docs/release-runbook.md` step 5).
  **A public repository needs nothing done**: the deploy workflow passes the repository it runs in
  and `bootstrap.sh` writes the block once, then keeps it (watch for
  `set    cloud.toml [release_source]` on the first deploy, `keep   release_source` after). To name
  another repository, set the repository variable `RELEASE_SOURCE_REPOSITORY` to `owner/name` before
  the deploy that first writes the block; once it is written, changing the variable changes nothing,
  and the block is edited on the box. A **private** repository needs a read token, which the
  workflow never carries, so there the variable is left unset and the block is added on the box by
  hand. A block already in the file, in any spelling, is never touched:

  ```toml
  [release_source]
  repository = "your-org/your-fork"
  token = "ghp_…"   # a private repository only; a public one needs none
  ```

  The block takes effect when `pos_cloud` next starts, which every deploy of a new commit does. The
  box then needs outbound HTTPS to the forge. It is an operator's path and never a store's, so a
  forge that is unreachable delays a release and stops no shop trading — and the upload route stays
  as the way past it. Without the block the button says so rather than failing obscurely.
- **Naming the cell**: a `[cell]` block in `secrets/cloud.toml` says which cell this deployment is
  ([ADR-0179](adr/0179-cells-the-directory-and-the-front-door.md)). **A single deployment needs
  nothing**: with no block it is the one cell, named `default`. A fork that will run a second cell
  commits `deploy/cells/<cell>.env` (copy `deploy/cells/example.env`); given those values as
  `CELL_*`, `bootstrap.sh` writes the block once and keeps it afterwards, and a value the cloud would
  refuse is warned about (`warn   …; [cell] not written`) and never fails the deploy. The block it
  writes, which can equally be added by hand on the box:

  ```toml
  [cell]
  cell_id = "vn1"                      # 3–32 of a-z, 0-9 and '-', starting with a letter
  country_alias = "vn"                 # optional
  home_country = "VN"                  # the country this cell's tenants are homed by
  base_url = "https://vn1.example.com" # the origin this cell answers on: https, no path
  runs_in = "VN"                       # the country its servers run in
  ```

  It holds no secret and no personal data. Every key but `country_alias` is required, an unknown key
  is refused, and a malformed value stops the boot naming the key. Servers outside the home country
  are logged as a warning at boot and shown on the console's Fleet screen, never refused. The block
  takes effect when `pos_cloud` next starts.

  **A second cell also needs the cell directory**: one JSON file, the same in every cell, mapping
  `tenants` (tenant slug → cell id), `countries` (country → default cell, with a `"*"` fallback) and
  `cells` (cell id → base URL), with a `directory_version` that only ever goes up. It holds no
  personal data. The owner, or a named delegate, signs it with the **directory key**, which is never
  the release key, using `minisign -S -m cells.json`. Put both files on the box and name them:

  ```toml
  directory_path = "/run/secrets/cells.json"   # the signature is read from cells.json.minisig
  directory_public_key = "RWQ…"                # the second line of the directory key's minisign.pub
  ```

  The two keys are set together or not at all. The cell reads the file at boot and again every five
  minutes, so replacing both files takes effect without a restart. It accepts a file only when the
  signature verifies, every entry is well-formed, the directory lists this cell at its own
  `base_url`, and the version is higher than the one it holds. Otherwise the Fleet screen shows why,
  and the directory already held stays in use. Until one is accepted, the cell answers for no tenant.
  To check what a cell answers, ask it: `curl https://vn1.example.com/.well-known/pos-cell?tenant=<slug>`
  names the tenant's home cell, from the directory this cell holds.
- **An HQ reading other cells**: a `[federation]` block in `secrets/cloud.toml` lets this cell's
  console show the daily rollups of stores in other cells, on `GET /admin/hq/rollups`
  ([ADR-0179](adr/0179-cells-the-directory-and-the-front-door.md) C10). **Most deployments need
  nothing**: with no block the view says it is not configured. For each other cell, ask its operator
  for an API key with the `read_rollups` scope and name the stores to read:

  ```toml
  [[federation.sources]]
  cell_id = "jp1"                                  # a cell the signed directory lists
  api_key = "<read_rollups key issued by jp1>"     # placeholder: the real key lives on the box only
  stores = ["<store ULID in jp1>"]                 # 1 to 1000 per cell
  ```

  The key is a secret: it lives in `cloud.toml` on the box, is never committed, and never appears in
  a log or an answer. The address is never configured here: it is the directory's `base_url` for
  that cell, so a cell the directory does not list is reported, not called. The console's Fleet screen
  shows the result as **HQ: other cells**: per store, its days and events, or why it was not read.
  **Only aggregates cross**: a store's daily event counts, no personal data. Each store's read has 10 seconds and
  1 MiB, follows no redirect, and the whole read has 30 seconds; a store not read says why. At most
  64 cells and 2,000 stores in all; a malformed block stops the boot naming the source.
- **Where backups rest**: set `BACKUP_COUNTRY` in `deploy/cells/<cell>.env` to the country the
  `RCLONE_REMOTE` bucket is in. `bootstrap.sh` records it with the cell's home country in `.env`,
  and every off-box backup then logs `region   backups rest in VN`, or warns when that country is
  not the cell's home country or was never recorded (ADR-0179). A warning never stops a backup.
- **Backups**: set up continuous backup once ([`deploy/README.md`](../deploy/README.md#continuous-backup)): a
  lost server then loses minutes instead of a day, and a drill proves it each week. Until then the console
  shows the alert "POS Cloud backups behind". `alert_backup_behind = false` in `cloud.toml` turns that alert off
  where the database is a provider's, who then keeps its copies.
- **Certificate export cron (the two `acme-*` modes)**: add the line below so renewals reach
  `secrets/tls/`, which is the path other services read
  ([ADR-0090](adr/0090-tls-postures.md)). `bootstrap.sh` runs the script once on each deploy, so
  the path exists from the first bring-up; cron is what keeps it current across a renewal.

  ```
  17 4 * * * cd ~/pos-cloud/deploy && ./tls-export.sh >> /var/log/tls-export.log 2>&1
  ```

  It exits non-zero and says why when it cannot export. **Nothing alerts on a stale export yet** —
  that follow-up is flagged in ADR-0090 — so until it lands, the log is the only signal, and a
  certificate that stopped being exported fails silently at expiry, weeks later.
- **Changing the TLS posture**: set the `TLS_MODE` secret and re-run the workflow. `TLS_MODE` and
  `DOMAIN` are supplied configuration, not generated secrets, so they are rewritten on the box when
  the environment provides them — unlike the database password, which is minted once and kept.
  Switching to or from `external` also changes `trusted_proxy_hops` in `secrets/cloud.toml`, which
  `bootstrap.sh` reconciles on every run; if it prints a `warn` that it could not (no root, no
  passwordless sudo), fix that line by hand before trusting the `/admin/login` rate limit.
- **Rotating a brought certificate (`byo-cert`)**: replace both files in
  `deploy/secrets/tls/`, then `docker compose -f deploy/compose.yml kill -s HUP caddy`. Nothing
  automates this — the source of those files is outside this deployment by definition.

- **HTTPS on the store LAN** ([ADR-0281](adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)).
  Nothing to configure in the cloud. It needs an environment key: the `systemd-creds` keeper in
  production, or `integration_secret` with the `file` keeper. Without one, no store server gets a
  certificate and every store keeps serving HTTP.
  - **What happens on its own.** POS Cloud makes the deployment's root the first time a store
    server sends its public key. That happens when the store server is activated or claimed with
    this release, or at its first renewal after it updates.
  - **Make a new key bundle** with `--store-lan-root` (section 5, keys) once the root exists. The
    root's fingerprint is on POS Console's Devices screen and on the Keys screen as K21.
  - **Roll out by canary**, as configuration only. In POS Console's shared settings, set
    `store_lan_tls.mode` ("HTTPS on the store's network") on one store or store group at a time:
    1. **`OFF`** (the default): nothing changes. The store server serves HTTP only.
    2. **`OFFERED`**: the store server opens its HTTPS port (8443 by default, `https_bind` in its
       `config.toml`) beside HTTP.
       - A till, kitchen display or POS Desktop that trusts the root moves to `https://` and
         `wss://`; one that does not keeps working over HTTP.
       - Each device trusts the root once, at its "Trust this store" step, or through your MDM
         profile.
       - Run the full till replay over HTTPS (`POS_EDGE_TLS=1 pnpm replay` in `ui/`) before
         `OFFERED` reaches a ring.
    3. **`REQUIRED`**, once the console's store list shows **0 devices on HTTP** for that store.
       - HTTP then serves only the health check, pairing, activation, the root download
         (`/api/pair/ca`) and the till's own files.
       - Everything else gets a `308` to HTTPS, so a device that does not trust the root yet is
         shown the trust step.
  - **The safety rules.** A store whose store server holds no certificate yet narrows nothing,
    whatever its mode: selling never waits for a certificate. To undo, set the mode back to
    `OFFERED` or `OFF`. The HTTPS port closes within seconds of an `OFF` reaching the store.
  - **The store's firewall** must allow the HTTPS port (8443/tcp) from the store's devices, as it
    allows 8787.

### After the server is lost

Stores keep selling meanwhile and send their events later. You need the key bundle with its passphrase, which
also holds the rclone configuration with the crypt remote.

1. Get a new server with Docker and rclone, copy `deploy/` onto it, open the key bundle and put its files in
   `deploy/secrets/`, `backup.env` included, and the rclone configuration where `rclone config file` says.
   **Make sure that the old server is off** and stays off.
2. `./recovery/restore.sh`, or `./recovery/restore.sh --at '2031-01-31 10:15+07'` to go back before a mistake.
   It refuses a server that has a database, and prints when the last write it recovered was made.
3. `./recovery/install.sh`, so that the new server is copied in its turn.
4. `./bootstrap.sh`, with the `CELL_SIZE` the old server had (`small` when none is given), then point the name in DNS at the new server.
5. `./recovery/objects.sh restore` brings back the pictures, the stores' archives and the old months of events.
6. **E-invoices are held**: nothing goes to the provider and no correction is numbered, because the numbers
   given in the lost minutes are not known here. `docker compose exec pos_cloud pos-cloud einvoice held` prints
   the last number of each correction symbol. Compare each with the provider's, then
   `pos-cloud einvoice release`, adding `<tenant id> <symbol>/<number>` for each that is higher at the provider.
   Ask the accountant about a correction the provider already has before you release: it may be sent again.
7. Do again what was done in the lost minutes and only the cloud knew:
   - a person removed, a role taken away, a key revoked: **first**, since each works again until then;
   - a person's data erased: the Data Protection contact runs the erasure again;
   - configuration published, devices paired, invitations;
   - orders from guests and vendors that no store had taken are gone, and so are the audit entries.

### Emptying a test cloud (before launch only)

Until launch the schema is corrected in place ([ADR-0350](adr/0350-each-database-is-built-from-one-baseline-and-a-ledger-says-what-was-applied.md)),
so a cloud built from an earlier text of it is refused at start: the log names the record and the database is
not touched. A test cloud is then emptied and built again. **Everything in it is lost**, the tenants, stores
and people included, and each test store is activated again.

```bash
cd deploy && docker compose down && docker volume ls --filter name=pgdata
```

Remove the volume that prints, start again, and enrol yourself as in section 4:

```bash
docker volume rm <the volume printed> && docker compose up -d
```

## 6. The store event bus

An activated store sends its committed events to the cloud over HTTPS with its device credential
([ADR-0143](adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)), and needs no
broker port. **This whole section is only for a fleet that chose NATS JetStream** for its events
(`POS_EDGE_NATS_URL` set on its stores, [ADR-0089](adr/0089-edge-event-bus-transport.md)); the
cloud's rollups, revenue reports, X/Z aggregation and reconciliation read the same events either way.

**The port is opt-in** ([ADR-0310](adr/0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md)).
Run `bootstrap.sh` once on the box with `NATS_PUBLIC=1`; the value is recorded in
`deploy/secrets/caddy.env` and kept by every later run, the deploy workflow's included, until a run
with `NATS_PUBLIC=0` closes it again. Then `bootstrap.sh` decides the rest, not a runbook step:

- **`NATS_PUBLIC=1` and a certificate in `deploy/secrets/tls/`** → `4222` published on `0.0.0.0`, TLS on.
- **`NATS_PUBLIC=1` and no certificate** → `4222` bound to loopback, TLS off, and the bootstrap log says why.
- **`NATS_PUBLIC=0`** (the default) → `4222` bound to loopback, TLS off, whatever certificate exists.

A box that published the port before ADR-0310 keeps it published on its first run after the upgrade
when `cloud.toml` arms the ingest cursor (an active `[nats]` table), and closes it when it does not;
the bootstrap log says which. The cloud's own cursor uses `tls://:<token>@<your DOMAIN>:4222` while
the port is published and `nats://:<token>@nats:4222` while it is not, and each run warns when
`cloud.toml` has the other.

With `NATS_PUBLIC=1` on the two ACME modes, a **first deploy leaves the bus closed** — Caddy has not
issued yet when bootstrap runs. Add the `tls-export.sh` cron line above, then redeploy (or wait for cron and
re-run the deploy): the second bootstrap finds the certificate and opens the port. Under
`TLS_MODE=external` nothing on the box issues a certificate, so the bus needs one placed in
`secrets/tls/` before it can open at all.

**Verify reachability before you trust it.** `nats` sits on the `internal: true` Docker network. A
published port is host→container DNAT, which *should* be unaffected by that flag, but this has not
been proven on a real box (ADR-0089 records it as unverified). From a machine outside the VPS:

```
nc -zv <your DOMAIN> 4222
```

If that fails while the bootstrap log says the port is published, the recorded fallback is to add
`- frontend` to the `nats` service's `networks` list in `deploy/compose.yml` and redeploy — at the
cost of giving the broker egress it does not need. Report which one your deployment needed.

**Restrict it at the host firewall** wherever the stores' addresses are knowable. Publishing `4222`
makes the broker internet-facing: no proxy, no Cloudflare, nothing in front of it but its TLS and
its token. Stores on residential or mobile connections have no stable address, so this is a
per-deployment judgement rather than something the compose file can decide.

**Then give each store its URL.** `POS_EDGE_NATS_URL` goes in the store's mode-0600 `env` file (the
new-store wizard emits it as a commented line), and it carries the token from
`deploy/secrets/nats.conf`:

```
POS_EDGE_NATS_URL=tls://:<the token from secrets/nats.conf>@<your DOMAIN>:4222
```

The `tls://` scheme is what makes the client require TLS — `nats://` would connect in plaintext and
the broker would reject it. The token belongs in the userinfo exactly as shown; `link-nats` lifts it
into the connect options, because the client library reads credentials only from there.

Recover the token with `sudo sed -n 's/  token: //p' deploy/secrets/nats.conf`. It is **not**
rotated by a redeploy: `bootstrap.sh` rewrites `nats.conf` on every run but carries the existing
token across, and refuses the run outright if it cannot read it — a rotated token would silently
break every store's publish and the cloud's own cursor at once.

## Kubernetes (optional)

Operators who already run a cluster can use the [`k8s/`](../k8s/README.md) lane instead of Compose. It
mirrors the same four backends and the same secret model; it is not the path the P8 exit criterion
measures, and the Compose lane above stays the default.
