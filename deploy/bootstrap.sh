#!/usr/bin/env bash
# deploy/bootstrap.sh — idempotent, server-side bootstrap for one country cell (P8b, ADR-0044).
#
# Run once on the VPS (the deploy workflow runs it over SSH, P8c). It mints the *internal*
# operational secrets ON THE BOX and writes them into ./secrets/, which is git-ignored
# (/deploy/secrets/ in .gitignore) and never returned to GitHub. It then brings the Compose
# stack up. Re-running is safe: an existing secret is kept, never rotated — so a second run
# does not lock you out of a database whose password you already deployed.
#
# What it generates (all mode 600, under ./secrets/):
#   pos.env         POSTGRES_USER / POSTGRES_PASSWORD / POSTGRES_DB
#   cloud.toml      pos_cloud config (bind, database_url with the postgres password);
#                   chowned to uid 10001 so the non-root app container can read it
#   nats.conf       NATS JetStream + a token, plus TLS on the client port when the bus is
#                   published: NATS_PUBLIC=1 and a certificate exists (ADR-0089, ADR-0310).
#                   Rewritten each run with the existing token carried across — the TLS half is
#                   derived, and a run that cannot read the token refuses.
#   garage.toml     Garage single-node config with an rpc_secret. The S3 access keys the cloud
#                   reads artifacts with are minted from the running server (step 7b) and
#                   appended to cloud.toml as [artifacts]; Garage generates them, so they are
#                   the one secret here that is captured rather than pre-generated.
#   caddy.env       TLS_MODE / DOMAIN / ACME_EMAIL / CF_DNS_API_TOKEN / GUEST_DOMAIN — the only values that
#                   come from OUTSIDE the box (GitHub secrets in the deploy workflow), plus
#                   TLS_RELOAD_SERVICES and NATS_PUBLIC (ADR-0310), which a run without it keeps. Unlike the generated secrets above, these are SUPPLIED
#                   configuration: when the environment provides DOMAIN the file is rewritten,
#                   so changing a secret and redeploying actually takes effect.
#   Caddyfile       the per-mode Caddyfile for the selected TLS_MODE, copied from
#                   ./Caddyfile.d/<mode>.caddy (ADR-0090). Generated, never committed — nothing
#                   here overwrites a version-controlled file.
#   tls/            fullchain.pem + privkey.pem, the one certificate path every consumer reads.
#                   Populated by the operator on TLS_MODE=byo-cert, by ./tls-export.sh on the
#                   two ACME modes, and by nobody on TLS_MODE=external.
#   setup-token.txt a one-time super-admin setup token, printed once — it authorizes
#                   enrolling the first super-admin (password + TOTP) through the
#                   first-boot provisioning route (wired in P8c), and is void thereafter
#
# It also writes ./.env beside compose.yml — NOT a secret, just the port publishes and image
# tags the selected posture implies, so a later `docker compose up -d` typed by hand reproduces
# the same posture instead of silently reverting to the defaults (ADR-0090).
#
# TLS_MODE (ADR-0090) is one of:
#   acme-http01  Caddy issues over HTTP-01 / TLS-ALPN. The default; needs :80 reachable.
#   acme-dns01   Caddy issues over Cloudflare DNS-01. Needs CF_DNS_API_TOKEN and the plugin image.
#   byo-cert     the operator installed secrets/tls/{fullchain,privkey}.pem. No ACME.
#   external     TLS terminates upstream; this box publishes HTTP only and trusts two proxy hops.
# It is never inferred from DOMAIN: inference cannot express the last two postures at all, and its
# fallthrough silently downgraded a managed domain with an empty token to a method that cannot work
# on a DNS-only record.
#
# First run needs the reach-the-box + certificate values in the environment, e.g.:
#   DOMAIN=cloud.example.com TLS_MODE=acme-dns01 ACME_EMAIL=ops@example.com \
#     CF_DNS_API_TOKEN=xxxx ./bootstrap.sh
# With no purchased domain, use the sslip.io fallback (the default mode, no Cloudflare token):
#   DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com ./bootstrap.sh
#
# The event bus's port 4222 is opt-in (ADR-0310): stores send their events over HTTPS (ADR-0143)
# unless the fleet chose NATS. To publish it, run once on the box with NATS_PUBLIC=1 (it is
# recorded and kept by later runs, the deploy workflow's included); NATS_PUBLIC=0 closes it again.
#
# Set POS_BOOTSTRAP_NO_UP=1 to generate secrets without starting the stack.
set -euo pipefail
umask 077

HERE="$(cd "$(dirname "$0")" && pwd)"
SECRETS="$HERE/secrets"
COMPOSE="$HERE/compose.yml"
# A server of a cell of two also answers the other one (ADR-0389); server.sh writes this file.
SERVER_ENV="$HERE/secrets/server.env"
COMPOSE_FILES=(-f "$COMPOSE")
if [ -e "$SERVER_ENV" ]; then COMPOSE_FILES+=(-f "$HERE/compose.servers.yml"); fi
APP_UID=10001   # MUST match the poscloud uid created in deploy/Dockerfile.

# 32 (or $1) random bytes as lowercase hex. openssl if present, else /dev/urandom.
rand_hex() {
  local n="${1:-32}"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex "$n"
  else
    od -An -tx1 -N "$n" /dev/urandom | tr -d ' \n'
  fi
}

mkdir -p "$SECRETS"
chmod 700 "$SECRETS"

# 1c. How to read and write cloud.toml. A bootstrap that has run before chowned this file to uid
#     $APP_UID mode 600 (step 2 below), so on a non-root deploy user — Oracle's `ubuntu`, and most
#     other cloud defaults — nothing can read or write it directly; it all has to go through
#     passwordless `sudo -n`, the same ladder the chown itself falls back to. Every caller in this
#     script goes through these helpers, and each one that did not has cost a broken deploy:
#     step 7b's `[artifacts]` guard had its EACCES swallowed by `2>/dev/null` and so read "not
#     written yet" on every run, and its append then aborted the whole bootstrap under `set -e`
#     after the stack was already up.
#
#     Content is appended from STDIN rather than passed as an argument on purpose: a `sudo -n sh -c
#     "…$key_secret…"` would put a freshly minted S3 secret in the process table, readable by anyone
#     on the box who can run `ps`.
cloud_toml_reader() {
  if [ -r "$SECRETS/cloud.toml" ]; then
    echo direct
  elif command -v sudo >/dev/null 2>&1 && sudo -n test -r "$SECRETS/cloud.toml" 2>/dev/null; then
    echo sudo
  else
    echo none
  fi
}

cloud_toml_writer() {
  if [ -w "$SECRETS/cloud.toml" ]; then
    echo direct
  elif command -v sudo >/dev/null 2>&1 && sudo -n test -w "$SECRETS/cloud.toml" 2>/dev/null; then
    echo sudo
  else
    echo none
  fi
}

# Prints present | absent | unreadable. "Could not tell" is a third answer and it has to be
# distinguishable from "absent", because the two call for opposite actions. It is printed rather
# than returned in `$?` because the first assignment after the call clobbers `$?`, which is exactly
# the trap the old `grep … 2>/dev/null` fell into.
cloud_toml_state() {
  case "$(cloud_toml_reader)" in
    direct) if grep -q "$1" "$SECRETS/cloud.toml"; then echo present; else echo absent; fi ;;
    sudo) if sudo -n grep -q "$1" "$SECRETS/cloud.toml"; then echo present; else echo absent; fi ;;
    *) echo unreadable ;;
  esac
}

# stdin -> the end of cloud.toml. Non-zero if it could not be written, with stdin drained either
# way so the producing group does not die on EPIPE under `set -o pipefail`.
cloud_toml_append() {
  case "$(cloud_toml_writer)" in
    direct) cat >> "$SECRETS/cloud.toml" ;;
    sudo) sudo -n tee -a "$SECRETS/cloud.toml" >/dev/null ;;
    *) cat >/dev/null; return 1 ;;
  esac
}

# Is $1 present as a TOP-LEVEL key — that is, above the first table header? That is the only
# position the cloud reads, and "present somewhere" is not the same question. Step 7b appends
# `[artifacts]`, so on any box that has completed a bootstrap the end of this file is *inside* that
# table, and a key appended there parses as `artifacts.<key>`: still at the start of its line, still
# found by a bare `grep -q`, and never read. So the check compares line numbers, and a file with no
# table at all counts every key as top-level. Answers 0 yes, 1 no, 2 could not read.
cloud_toml_key_is_top_level() {
  cmd="k=\$(grep -n '^$1' '$SECRETS/cloud.toml' | head -1 | cut -d: -f1);"
  cmd="$cmd [ -n \"\$k\" ] || exit 1;"
  cmd="$cmd t=\$(grep -n '^\\[' '$SECRETS/cloud.toml' | head -1 | cut -d: -f1);"
  cmd="$cmd [ -z \"\$t\" ] || [ \"\$k\" -lt \"\$t\" ]"
  case "$(cloud_toml_reader)" in
    direct) sh -c "$cmd" 2>/dev/null ;;
    sudo) sudo -n sh -c "$cmd" 2>/dev/null ;;
    *) return 2 ;;
  esac
}

# Mints a 32-byte secret into a top-level key of cloud.toml IF ABSENT, and NEVER rewrites one it
# finds — a shared secret that changes breaks every caller already holding it.
#
# Answers: 0 added, 1 already there, 2 could not read the file, 3 could not write it.
#
# **The status is the whole point of this function.** The two reconciles below used to build a
# command string ending `…; echo added; fi` and read the `if`'s success as proof. It is not: the
# pieces are joined with `;`, so on a file this user cannot touch the `grep` fails, the write fails,
# and `echo added` runs anyway — reporting "set" for a key that was never written, with the EACCES
# swallowed by `2>/dev/null`. That is not a hypothetical: deploy #18 printed
# `set cloud.toml table_token_secret` and the cloud then booted saying `no table_token_secret
# configured`. So this function does not trust the write. It re-reads the file afterwards and
# confirms the key is there AND top-level, and only then answers "added".
#
# The value is generated INSIDE the privileged shell, so what reaches `sudo`'s argv is the text
# `openssl rand -hex 32` and never the secret, which `ps` would otherwise show to anyone on the box.
# `rand_hex` is a function in this shell and unreachable from there, so its /dev/urandom fallback is
# inlined for a box without openssl.
#
# $2 is a comment line and MUST NOT contain a `/`: it is interpolated into a `sed s//…/`
# replacement, where a slash ends the expression and sed answers "unknown option to `s'".
cloud_toml_mint_key_if_absent() {
  case "$2" in
    */*) echo "warn   internal error: the note for $1 contains a slash, which sed cannot take" >&2; return 3 ;;
  esac
  case "$(cloud_toml_state "^$1")" in
    present) return 1 ;;
    unreadable) return 2 ;;
    *) ;;
  esac
  [ "$(cloud_toml_writer)" = none ] && return 3

  mint="v=\"\$(openssl rand -hex 32 2>/dev/null || od -An -tx1 -N32 /dev/urandom | tr -d ' \\n')\";"
  mint="$mint if grep -q '^\\[' '$SECRETS/cloud.toml'; then"
  mint="$mint sed -i \"0,/^\\[/s//$2\\n$1 = \\\"\$v\\\"\\n\\n&/\" '$SECRETS/cloud.toml';"
  mint="$mint else printf '\\n%s\\n%s = \"%s\"\\n' '$2' '$1' \"\$v\" >> '$SECRETS/cloud.toml'; fi"
  case "$(cloud_toml_writer)" in
    direct) sh -c "$mint" 2>/dev/null || return 3 ;;
    sudo) sudo -n sh -c "$mint" 2>/dev/null || return 3 ;;
    *) return 3 ;;
  esac

  cloud_toml_key_is_top_level "$1" || return 3
  return 0
}

# 1. PostgreSQL credentials.
if [ ! -e "$SECRETS/pos.env" ]; then
  cat > "$SECRETS/pos.env" <<EOF
POSTGRES_USER=pos
POSTGRES_PASSWORD=$(rand_hex 24)
POSTGRES_DB=poscloud
EOF
  chmod 600 "$SECRETS/pos.env"
  echo "create pos.env"
else
  echo "keep   pos.env"
fi
# Read the credentials back so cloud.toml matches whether or not pos.env was just created.
PG_USER="$(sed -n 's/^POSTGRES_USER=//p' "$SECRETS/pos.env")"
PG_PW="$(sed -n 's/^POSTGRES_PASSWORD=//p' "$SECRETS/pos.env")"
PG_DB="$(sed -n 's/^POSTGRES_DB=//p' "$SECRETS/pos.env")"

# 1b. The TLS posture (ADR-0090). Resolved BEFORE cloud.toml, because the posture decides
#     trusted_proxy_hops and that value has to be right the first time cloud.toml is written.
#
#     caddy.env holds SUPPLIED configuration, not generated secrets, so the "keep, never rotate"
#     rule does not apply to it: when the environment provides DOMAIN the file is rewritten. That is
#     deliberate and it fixes a real wart — until now, changing the DOMAIN secret and redeploying
#     did nothing at all, because the file was kept. An empty DOMAIN counts as "not supplied" (the
#     deploy workflow interpolates an empty string for an unset secret), so a re-run with no
#     environment keeps whatever the box already has.
tls_mode_is_valid() {
  case "$1" in
    acme-http01 | acme-dns01 | byo-cert | external) return 0 ;;
    *) return 1 ;;
  esac
}

# NATS_PUBLIC as this box last recorded it (ADR-0310), read before caddy.env may be rewritten below,
# so that the rewrite carries it across: the deploy workflow supplies DOMAIN on every run and never
# NATS_PUBLIC. Step 3 decides the value; this only keeps it.
RECORDED_NATS_PUBLIC=""
if [ -e "$SECRETS/caddy.env" ]; then
  RECORDED_NATS_PUBLIC="$(sed -n 's/^NATS_PUBLIC=//p' "$SECRETS/caddy.env" | tail -1)"
fi

if [ -n "${DOMAIN:-}" ]; then
  TLS_MODE="${TLS_MODE:-acme-http01}"
  tls_mode_is_valid "$TLS_MODE" ||
    { echo "TLS_MODE='$TLS_MODE' is not one of: acme-http01 acme-dns01 byo-cert external" >&2; exit 1; }
  # Per-mode inputs, checked here and REFUSED rather than downgraded. The old code fell through to
  # HTTP-01 when a managed domain had no token, which cannot work on a DNS-only record: the cell got
  # no certificate and the log said HTTP-01 was chosen on purpose.
  case "$TLS_MODE" in
    acme-http01 | acme-dns01)
      : "${ACME_EMAIL:?set ACME_EMAIL=you@example.com — TLS_MODE=$TLS_MODE issues over ACME}"
      ;;
    *) : "${ACME_EMAIL:=}" ;;
  esac
  if [ "$TLS_MODE" = "acme-dns01" ]; then
    : "${CF_DNS_API_TOKEN:?TLS_MODE=acme-dns01 needs CF_DNS_API_TOKEN (Cloudflare Zone:DNS:Edit on the one zone). It is not optional and is never downgraded to HTTP-01, which cannot answer a challenge for a DNS-only record}"
  else
    : "${CF_DNS_API_TOKEN:=}"
  fi
  cat > "$SECRETS/caddy.env" <<EOF
# Caddy TLS posture and hostname (written by bootstrap.sh from the deploy environment; ADR-0090).
# Never commit. TLS_MODE is one of acme-http01 | acme-dns01 | byo-cert | external.
TLS_MODE=$TLS_MODE
DOMAIN=$DOMAIN
ACME_EMAIL=$ACME_EMAIL
CF_DNS_API_TOKEN=$CF_DNS_API_TOKEN
# The guest page's own host (ADR-0283 decision 1), or empty to keep it on DOMAIN. Optional.
GUEST_DOMAIN=${GUEST_DOMAIN:-}
# Compose services that tls-export.sh should SIGHUP after a certificate change (space-separated).
# The event bus reads the exported certificate (ADR-0089) and re-reads it on SIGHUP, which is what
# keeps it from serving a stale certificate until expiry and then going dark silently.
TLS_RELOAD_SERVICES=${TLS_RELOAD_SERVICES:-nats}
EOF
  if [ -n "$RECORDED_NATS_PUBLIC" ]; then
    printf 'NATS_PUBLIC=%s\n' "$RECORDED_NATS_PUBLIC" >> "$SECRETS/caddy.env"
  fi
  chmod 600 "$SECRETS/caddy.env"
  echo "write  caddy.env (TLS_MODE=$TLS_MODE, DOMAIN=$DOMAIN)"
elif [ ! -e "$SECRETS/caddy.env" ]; then
  echo "set DOMAIN=your.host (or <vps-ip>.sslip.io) before the first bootstrap" >&2
  echo "./doctor.sh checks every input and prerequisite this script needs, and says how to fix each" >&2
  exit 1
else
  echo "keep   caddy.env (no DOMAIN in the environment)"
  # GUEST_DOMAIN may be added to a box that already has its posture (ADR-0283 decision 1): it is
  # supplied configuration like DOMAIN, so a value given now replaces the recorded one.
  if [ -n "${GUEST_DOMAIN:-}" ]; then
    if grep -q '^GUEST_DOMAIN=' "$SECRETS/caddy.env"; then
      sed -i "s/^GUEST_DOMAIN=.*/GUEST_DOMAIN=$GUEST_DOMAIN/" "$SECRETS/caddy.env"
    else
      printf 'GUEST_DOMAIN=%s\n' "$GUEST_DOMAIN" >> "$SECRETS/caddy.env"
    fi
    echo "set    caddy.env GUEST_DOMAIN=$GUEST_DOMAIN"
  fi
fi

CADDY_TLS_MODE="$(sed -n 's/^TLS_MODE=//p' "$SECRETS/caddy.env")"
CADDY_DOMAIN="$(sed -n 's/^DOMAIN=//p' "$SECRETS/caddy.env")"
CADDY_GUEST_DOMAIN="$(sed -n 's/^GUEST_DOMAIN=//p' "$SECRETS/caddy.env")"
# A caddy.env written before ADR-0090 has no TLS_MODE line. Do NOT default it to acme-http01 —
# a box that was on the Cloudflare path would silently change posture and stop renewing. Infer the
# posture once from the rule that file was written under, record it, and say so.
if [ -z "$CADDY_TLS_MODE" ]; then
  CADDY_CF_TOKEN="$(sed -n 's/^CF_DNS_API_TOKEN=//p' "$SECRETS/caddy.env")"
  case "$CADDY_DOMAIN" in
    *.sslip.io) CADDY_TLS_MODE=acme-http01 ;;
    *) [ -n "$CADDY_CF_TOKEN" ] && CADDY_TLS_MODE=acme-dns01 || CADDY_TLS_MODE=acme-http01 ;;
  esac
  printf 'TLS_MODE=%s\n' "$CADDY_TLS_MODE" >> "$SECRETS/caddy.env"
  echo "migrate caddy.env had no TLS_MODE; recorded the posture it was already running: $CADDY_TLS_MODE"
fi
tls_mode_is_valid "$CADDY_TLS_MODE" ||
  { echo "TLS_MODE='$CADDY_TLS_MODE' in $SECRETS/caddy.env is not a known posture" >&2; exit 1; }

# A caddy.env written before the bus consumed the certificate has no reload list. Add it, so a
# renewal actually reaches the broker instead of leaving it on a certificate that will expire.
if ! grep -q '^TLS_RELOAD_SERVICES=' "$SECRETS/caddy.env"; then
  printf 'TLS_RELOAD_SERVICES=nats\n' >> "$SECRETS/caddy.env"
  echo "migrate caddy.env had no TLS_RELOAD_SERVICES; set it to 'nats' so a renewal reloads the bus"
fi

# How many proxies in front of pos_cloud are trusted to have appended to X-Forwarded-For. One is
# the bundled Caddy. Under `external` the chain is client, upstream-terminator, caddy — so the real
# client is two back, and leaving this at 1 would key the /admin/login rate limit on the
# terminator's single address: every admin in one bucket, one person's wrong passwords locking out
# the rest (ADR-0067 slice 5, ADR-0090).
case "$CADDY_TLS_MODE" in
  external) TRUSTED_PROXY_HOPS=2 ;;
  *) TRUSTED_PROXY_HOPS=1 ;;
esac

# Refuse a byo-cert posture with no certificate HERE, before anything else is generated. Checking it
# later would mean a first run that mints the one-time super-admin setup token, prints it, and then
# aborts — the token survives in cloud.toml but the operator never sees it again, because a re-run
# takes the "keep" branch and prints nothing.
if [ "$CADDY_TLS_MODE" = "byo-cert" ]; then
  for f in fullchain.pem privkey.pem; do
    [ -s "$SECRETS/tls/$f" ] ||
      { echo "TLS_MODE=byo-cert needs $SECRETS/tls/$f (non-empty). Install the certificate and key there, then re-run." >&2; exit 1; }
  done
fi

# 2. pos_cloud config. The database password lives here (libpq keyword form), never in the
#    environment. The ingest cursor and the retention cron start off — each is armed by
#    editing this file, both deliberate decisions rather than defaults (ADR-0031, ADR-0035).
if [ ! -e "$SECRETS/cloud.toml" ]; then
  # Capture the token now so we can print it in step 6 without re-reading the file — after the
  # chown below the deploy user may no longer be able to read a 600 file owned by $APP_UID.
  SETUP_TOKEN="$(rand_hex 32)"
  INTERNAL_SECRET="$(rand_hex 32)"
  TABLE_TOKEN_SECRET="$(rand_hex 32)"
  ARCHIVE_KEY_SECRET="$(rand_hex 32)"
  INTEGRATION_SECRET="$(rand_hex 32)"
  # The heredoc is unquoted so the secrets above interpolate, which also makes every backtick in
  # it a command substitution that RUNS on the box. Write a backtick in a comment below as \`.
  # deploy/tests/cloud-toml-reconcile.sh (I2) fails on one that is not escaped.
  cat > "$SECRETS/cloud.toml" <<EOF
# pos_cloud boot config (generated by bootstrap.sh; ADR-0044/ADR-0045). Never commit.
bind = "0.0.0.0:8080"
database_url = "host=postgres port=5432 user=$PG_USER password=$PG_PW dbname=$PG_DB"

# One-time super-admin setup token (ADR-0045): it authorises enrolling the first super-admin
# at POST /admin/setup and is void once that admin exists. Remove this line after enrolment to
# turn the setup route off (a 404).
admin_setup_token = "$SETUP_TOKEN"

# The shared secret the three /internal/* routes require in X-Pos-Internal-Key (ADR-0097).
# pos_cloud REFUSES TO START without it: this file is not checked for unknown keys, so if
# absence meant "authentication off" a misspelled key name would look set and be missing.
# It is defence in depth, not a replacement for the proxy deny below — keep both.
internal_shared_secret = "$INTERNAL_SECRET"

# The secret the cloud signs a table's QR token with (ADR-0057). Generated here rather than left
# out, because \`pos_cloud\` treats absence as "QR ordering off" and logs one warn line on boot —
# so a box provisioned without it prints table QR sheets that lead nowhere, and the only clue is a
# line nobody reads. Turning the feature on should be a decision about the shop, not an accident
# of which secrets the installer happened to write.
table_token_secret = "$TABLE_TOKEN_SECRET"

# The secret every store's archive key is wrapped under before it is written to the database
# (ADR-0124 Amendment 1). Exactly 64 hex characters — it is a 32-byte key, not a passphrase, and
# pos_cloud refuses to start on a malformed one.
#
# It lives HERE and nowhere else, and that is the whole point: backup.sh ships a pg_dump of the
# cloud database off-box with rclone, to the same tier the sealed store archives sync to. This
# file is not in that dump, so the archives travel as ciphertext the archive tier cannot open.
# Losing this value orphans every key already wrapped under it, so it is minted once and never
# rotated — the same rule as every other secret in this file.
archive_key_secret = "$ARCHIVE_KEY_SECRET"

# The key every vendor connection's credentials are sealed under before they are written to the
# database (ADR-0153): an e-invoice provider's account, a payment gateway's API key. 64 hex
# characters, and pos_cloud refuses to start on a malformed one. Kept here and out of the database
# for the reason archive_key_secret is: the off-box pg_dump carries the ciphertext, never the key.
# Losing it orphans every credential sealed under it, so it is minted once and never rotated.
integration_secret = "$INTEGRATION_SECRET"

# How many proxies in front of this process are trusted to have appended to X-Forwarded-For
# (ADR-0090). Derived from TLS_MODE, not hand-set: 1 behind the bundled Caddy, 2 when TLS
# terminates upstream. bootstrap.sh reconciles this line on every run, because getting it wrong
# keys the /admin/login rate limit on the wrong address.
trusted_proxy_hops = $TRUSTED_PROXY_HOPS

# The ingest cursor is off until stores publish to JetStream (ADR-0031). To arm it,
# uncomment and use the token from secrets/nats.conf. The token belongs in the URL's userinfo
# exactly as written — link-nats lifts it into the connect options, because async-nats itself reads
# credentials only from there and would otherwise drop it (ADR-0089's correction).
#
# The scheme and host are NOT free choices (production-readiness D2, ADR-0310). While the bus is not
# published (NATS_PUBLIC=0, the default) its port stays on 127.0.0.1 with TLS off, and this container
# uses the plaintext \`nats://:THE_NATS_TOKEN@nats:4222\`, which is safe only because the port is
# then reachable from the Docker network alone. Once NATS_PUBLIC=1 and secrets/tls holds a
# certificate this script puts TLS on the broker's client port for EVERY client, this container
# included — so \`nats://\` is refused as plaintext, and \`tls://…@nats:4222\` fails hostname
# verification, because the certificate is issued for DOMAIN and \`nats\` is a Docker network alias
# that can never appear on it. Then use the public name the certificate actually carries:
#
#   url = "tls://:THE_NATS_TOKEN@YOUR_DOMAIN:4222"
#
# which means this container reaches its own host by its public address — an ordinary hairpin on a
# VPS with a public IP. Each run of this script warns when the url does not match. Do not mix the two.
#
# \`stream\` must be the same name every store publishes into, and the console's new-store wizard
# generates POS_FLEET / pos.fleet.events into each store's config.toml (ADR-0087 Amendment 1). One
# stream, one subject, fleet-wide: this cursor binds ONE stream, so a fork that renames either must
# rename it on both sides at once — otherwise the fleet publishes into a stream nobody reads, and
# nothing anywhere reports an error. \`filter_subject\` is left unset, which means every subject the
# stream captures. The cloud may start before any store: it then creates the stream itself, capturing
# \`subject\` (default \`pos.fleet.events\`, the subject the wizard writes into each store):
#
# \`max_messages\` and \`max_bytes\` are the **fleet's** ceiling, and this is the only place that can set
# it (ADR-0087 Amendment 2). Every store publishes into one stream, so the fill rate is the whole
# estate's — and the stores cannot size it: the edge creates the stream with a conservative default
# and its \`get_or_create_stream\` never reconciles an existing one, so whatever the first box to
# connect asked for stays in force until this cloud changes it. It is reconciled onto the stream on
# each alert tick, and the 80% alert watches the same reading. Raise both when the estate grows;
# \`-1\` is unlimited, which is a decision about the disk this broker sits on:
# [nats]
# url = "nats://:THE_NATS_TOKEN@nats:4222"
# stream = "POS_FLEET"
# durable = "cloud_ingest"
# max_messages = 1000000
# max_bytes = 1073741824

# retention_days is a legal decision, never a code default (ADR-0035). Set it from the
# country's configured retention period to arm the PII-masking cron; absent = cron off.
# retention_days = 365
EOF
  chmod 600 "$SECRETS/cloud.toml"
  echo "create cloud.toml"
  CLOUD_TOML_CREATED=1
else
  echo "keep   cloud.toml"
  CLOUD_TOML_CREATED=0
  # trusted_proxy_hops is DERIVED from TLS_MODE, not a secret, so unlike everything else in this
  # file it is reconciled on every run — otherwise switching a live cell to TLS_MODE=external would
  # leave the hop count at 1 and quietly collapse every admin onto one rate-limit bucket. A previous
  # run chowned this file to $APP_UID mode 600, so a non-root deploy user can neither read nor write
  # it; that is why this uses the same `sudo -n` ladder as the chown below, and why failing at both
  # is reported loudly rather than passed over.
  # ADDING a top-level key means inserting it ABOVE the first table header, never appending it to
  # the end of the file (production-readiness D1). Step 4 appends `[artifacts]` when Garage answers,
  # so on any box that has completed a bootstrap the end of cloud.toml is *inside* that table — and
  # a bare `trusted_proxy_hops` written there becomes `artifacts.trusted_proxy_hops`, which the
  # cloud never reads. It would then quietly keep the default hop count while this script reported
  # "set": exactly the failure the comment above says the reconcile exists to prevent.
  hops_note='# Trusted X-Forwarded-For hops, derived from TLS_MODE (ADR-0090).'
  hops_cmd="if grep -q '^trusted_proxy_hops' '$SECRETS/cloud.toml'; then"
  hops_cmd="$hops_cmd sed -i 's/^trusted_proxy_hops = .*/trusted_proxy_hops = $TRUSTED_PROXY_HOPS/' '$SECRETS/cloud.toml';"
  hops_cmd="$hops_cmd elif grep -q '^\\[' '$SECRETS/cloud.toml'; then"
  hops_cmd="$hops_cmd sed -i '0,/^\\[/s//$hops_note\\ntrusted_proxy_hops = $TRUSTED_PROXY_HOPS\\n\\n&/' '$SECRETS/cloud.toml';"
  hops_cmd="$hops_cmd else printf '\\n%s\\ntrusted_proxy_hops = %s\\n' '$hops_note' '$TRUSTED_PROXY_HOPS' >> '$SECRETS/cloud.toml'; fi"
  if sh -c "$hops_cmd" 2>/dev/null; then
    echo "set    cloud.toml trusted_proxy_hops = $TRUSTED_PROXY_HOPS (TLS_MODE=$CADDY_TLS_MODE)"
  elif command -v sudo >/dev/null 2>&1 && sudo -n sh -c "$hops_cmd" 2>/dev/null; then
    echo "set    cloud.toml trusted_proxy_hops = $TRUSTED_PROXY_HOPS (via sudo; TLS_MODE=$CADDY_TLS_MODE)"
  else
    echo "warn   could not set trusted_proxy_hops = $TRUSTED_PROXY_HOPS in $SECRETS/cloud.toml (need root or passwordless sudo)"
    echo "warn   TLS_MODE=$CADDY_TLS_MODE requires it: set it by hand and restart pos_cloud, or the /admin/login rate limit throttles by the proxy's address instead of the client's"
  fi
  # guest_host is DERIVED from caddy.env's GUEST_DOMAIN (ADR-0283 decision 1, security finding G1)
  # and reconciled the same way as trusted_proxy_hops: Caddy answers for the name, and pos_cloud
  # must know it to serve only the guest page there. Inserted above the first table header for the
  # same reason. An empty GUEST_DOMAIN leaves cloud.toml alone. The value is checked first because
  # it is spliced into a sed expression.
  if [ -n "$CADDY_GUEST_DOMAIN" ]; then
    case "$CADDY_GUEST_DOMAIN" in
      *[!a-z0-9.:-]*)
        echo "warn   GUEST_DOMAIN='$CADDY_GUEST_DOMAIN' is not a lower-case host name; guest_host not set"
        ;;
      *)
        guest_note='# The guest page has a host of its own, from GUEST_DOMAIN (ADR-0283).'
        guest_line="guest_host = \"$CADDY_GUEST_DOMAIN\""
        guest_cmd="if grep -q '^guest_host' '$SECRETS/cloud.toml'; then"
        guest_cmd="$guest_cmd sed -i 's/^guest_host = .*/$guest_line/' '$SECRETS/cloud.toml';"
        guest_cmd="$guest_cmd elif grep -q '^\\[' '$SECRETS/cloud.toml'; then"
        guest_cmd="$guest_cmd sed -i '0,/^\\[/s//$guest_note\\n$guest_line\\n\\n&/' '$SECRETS/cloud.toml';"
        guest_cmd="$guest_cmd else printf '\\n%s\\n%s\\n' '$guest_note' '$guest_line' >> '$SECRETS/cloud.toml'; fi"
        if sh -c "$guest_cmd" 2>/dev/null; then
          echo "set    cloud.toml guest_host = $CADDY_GUEST_DOMAIN"
        elif command -v sudo >/dev/null 2>&1 && sudo -n sh -c "$guest_cmd" 2>/dev/null; then
          echo "set    cloud.toml guest_host = $CADDY_GUEST_DOMAIN (via sudo)"
        else
          echo "warn   could not set guest_host in $SECRETS/cloud.toml (need root or passwordless sudo); the guest page stays on $CADDY_DOMAIN"
        fi
        ;;
    esac
  fi
  # table_token_secret is minted IF ABSENT and never rewritten. Boxes bootstrapped before this line
  # existed have no QR ordering and no error to show for it — absence means "feature off" plus one
  # warn line at boot — so an upgrade run should turn it on. Rewriting an existing one would
  # invalidate every table QR already printed and stuck to a table, which is why neither of these
  # two reconciles touches a value it finds.
  qr_note='# QR table-token signing secret (ADR-0057), added by a later bootstrap run.'
  # `|| rc=$?`, never a bare call read by `case "$?"`. This file runs under `set -e`, where a
  # function answering a non-zero status IS a failing command: the bare spelling exits bootstrap
  # before the `case` is ever reached. Not theoretical — deploy #19 died on this line's twin
  # below, on the *ordinary* "already there" answer, after this reconcile had just succeeded. `||`
  # puts the call in an AND-OR list, which `set -e` exempts, and captures the status in the same
  # step. Four outcomes are only worth distinguishing if the shell lives long enough to read them.
  qr_rc=0
  cloud_toml_mint_key_if_absent table_token_secret "$qr_note" || qr_rc=$?
  case "$qr_rc" in
    0) echo "set    cloud.toml table_token_secret (QR ordering was off on this box)" ;;
    1) ;;
    2) echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo); QR ordering may still be off" ;;
    *) echo "warn   could not write table_token_secret to $SECRETS/cloud.toml (need root or passwordless sudo); QR ordering stays off" ;;
  esac

  # internal_shared_secret is minted IF ABSENT on the same terms — and it is the one this file most
  # needed and did not have. ADR-0097 made it a BOOT REQUIREMENT: `Config::validate` refuses to
  # start without it, deliberately, because this file is not checked for unknown keys and so a
  # misspelled name would look set and be absent. The template in step 2 writes it, which covers
  # every box created since. A box created BEFORE it existed takes the "keep cloud.toml" branch —
  # correctly, secrets are never rotated — and until this block there was nothing to add the key on
  # the upgrade run. The first image carrying the requirement then crash-looped on boot while the
  # deploy reported success, because bootstrap had genuinely finished: everything it was asked to
  # do, it did.
  #
  # That the reconciles above existed and this one did not is the whole defect, and the priority was
  # exactly inverted. Missing `table_token_secret` means one feature is off plus a warn line;
  # missing `trusted_proxy_hops` means a wrong rate-limit bucket. Missing THIS means the cloud does
  # not run at all. The two survivable gaps had an upgrade path and the fatal one did not.
  secret_note='# Shared secret the three internal routes require (ADR-0097), added by a later bootstrap run.'
  secret_rc=0
  cloud_toml_mint_key_if_absent internal_shared_secret "$secret_note" || secret_rc=$?
  case "$secret_rc" in
    0) echo "set    cloud.toml internal_shared_secret (this box predates ADR-0097; pos_cloud could not have started without it)" ;;
    1) ;;
    2) echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo); cannot tell whether internal_shared_secret is set" ;;
    *) echo "warn   could not write internal_shared_secret to $SECRETS/cloud.toml (need root or passwordless sudo)" ;;
  esac
  # Whatever the branch above did, say so plainly if the key is not where the cloud reads it. This
  # is the one key whose misplacement is fatal, and a box can reach here with the key sitting inside
  # `[artifacts]` because a person appended it by hand — which is the natural thing to do and the
  # wrong thing to do. Only asserted when the file could actually be read: a `2` means "could not
  # tell", and the branch above has already said so.
  # archive_key_secret is minted IF ABSENT on the same terms. Unlike internal_shared_secret its
  # absence is not fatal — pos_cloud boots and turns store archives off, saying so — which is
  # exactly why it needs a reconcile: a box upgraded across ADR-0124 would otherwise run happily
  # with no store backing its database up, and the only clue would be a warn line on boot.
  archive_note='# Secret every store archive key is wrapped under (ADR-0124), added by a later bootstrap run.'
  archive_rc=0
  cloud_toml_mint_key_if_absent archive_key_secret "$archive_note" || archive_rc=$?
  case "$archive_rc" in
    0) echo "set    cloud.toml archive_key_secret (store archives were off on this box)" ;;
    1) ;;
    2) echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo); cannot tell whether archive_key_secret is set" ;;
    *) echo "warn   could not write archive_key_secret to $SECRETS/cloud.toml (need root or passwordless sudo); store archives stay off" ;;
  esac

  # integration_secret on the same terms: without it pos_cloud boots and refuses to store a vendor
  # credential (ADR-0153), so a box upgraded across that record would have an Integrations screen
  # that cannot save a password, and only a warn line on boot to say why.
  integration_note='# Key every vendor connection credential is sealed under (ADR-0153), added by a later bootstrap run.'
  integration_rc=0
  cloud_toml_mint_key_if_absent integration_secret "$integration_note" || integration_rc=$?
  case "$integration_rc" in
    0) echo "set    cloud.toml integration_secret (vendor credentials could not be stored on this box)" ;;
    1) ;;
    2) echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo); cannot tell whether integration_secret is set" ;;
    *) echo "warn   could not write integration_secret to $SECRETS/cloud.toml (need root or passwordless sudo); vendor credentials stay refused" ;;
  esac

  toplevel_rc=0
  cloud_toml_key_is_top_level internal_shared_secret || toplevel_rc=$?
  if [ "$toplevel_rc" = 1 ]; then
    echo "warn   internal_shared_secret is missing or below the first [table] header in $SECRETS/cloud.toml, so pos_cloud will REFUSE TO START (ADR-0097)"
    echo "warn   a key appended to the end of that file lands inside [artifacts] and is never read: move it ABOVE the first [table] header, then restart pos_cloud"
  fi
fi
# The pos_cloud container runs as uid $APP_UID and must read this 600 file (root ignores the
# mode; the app user does not). Deploying as root chowns directly; deploying as a non-root sudo
# user (the common cloud default, e.g. Oracle's `ubuntu`) falls back to passwordless `sudo -n`.
# Without either, the app cannot read its config — a warning, not a hard failure, so the rest of
# bootstrap still runs and the cause is visible in the log.
if chown "$APP_UID:$APP_UID" "$SECRETS/cloud.toml" 2>/dev/null; then
  :
elif command -v sudo >/dev/null 2>&1 && sudo -n chown "$APP_UID:$APP_UID" "$SECRETS/cloud.toml" 2>/dev/null; then
  echo "chown  cloud.toml -> $APP_UID (via sudo; non-root deploy user)"
else
  echo "warn   could not chown cloud.toml to $APP_UID (need root or passwordless sudo); pos_cloud may be unable to read it"
fi

# 2c. Where the console's "Fetch from the release" button reads (ADR-0088 Amendment 4). The deploy
#     workflow passes RELEASE_SOURCE_REPOSITORY, the repository it deploys from when that
#     repository is public (or whatever its RELEASE_SOURCE_REPOSITORY variable names), and this
#     writes a [release_source] block naming it, once. A block already in the file is kept exactly
#     as it is: an operator may have added a token for a private repository, which is a secret this
#     script is never handed. Without the block the button says so and the upload route stays the
#     way in, so nothing here is worth failing a deploy for. It takes effect when pos_cloud next
#     starts, which every deploy of a new commit does.
if [ -n "${RELEASE_SOURCE_REPOSITORY:-}" ]; then
  # Any uncommented mention counts as present, not just this script's own `[release_source]`:
  # TOML also spells the table `[ release_source ]`, `release_source.repository = …` or an inline
  # table, and defining it twice is a parse error that pos_cloud refuses to start on. Keeping a
  # block that was never there costs a button; writing a second one costs the cloud.
  release_state="$(cloud_toml_state '^[^#]*release_source')"
  if [ "$release_state" = present ]; then
    echo "keep   release_source (already in cloud.toml)"
  elif [ "$release_state" = unreadable ]; then
    echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo); [release_source] not written"
  elif ! [[ "$RELEASE_SOURCE_REPOSITORY" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
    # The value lands inside a TOML string: only owner/name, on one line, is let through.
    echo "warn   RELEASE_SOURCE_REPOSITORY is not owner/name; [release_source] not written"
  else
    {
      echo ""
      echo "# The repository the console's Fetch from the release button reads (ADR-0088 Amendment 4)."
      echo "# Written by bootstrap.sh from the deploy workflow; a private repository also needs token = \"...\"."
      echo "[release_source]"
      echo "repository = \"$RELEASE_SOURCE_REPOSITORY\""
    } | cloud_toml_append &&
      echo "set    cloud.toml [release_source] repository = $RELEASE_SOURCE_REPOSITORY" ||
      echo "warn   could not write $SECRETS/cloud.toml (need root or passwordless sudo); [release_source] not written"
  fi
fi

# 2d. Which cell this deployment is (ADR-0179 C1, C8). The deploy workflow reads the cell's
#     non-secret values from deploy/cells/<cell>.env and passes them here as CELL_*; this writes a
#     [cell] block from them, once. A block already in the file is kept exactly as it is: the
#     operator may have added the directory keys (C2), and renaming a cell is a decision made by
#     hand, never by a deploy. Nothing passed is level 0, the one default cell, and writes nothing.
#     A value that would not pass the cloud's own check is refused here with a warning, because a
#     block pos_cloud cannot read stops it from starting, and a cell with no block still serves.
if [ -n "${CELL_ID:-}" ]; then
  # `[cell]`, `[ cell ]`, `cell.cell_id = …` and an inline `cell = {…}` all define the table.
  cell_state="$(cloud_toml_state '^[[:space:]]*\(\[[[:space:]]*cell[[:space:]]*\]\|cell[[:space:]]*[.=]\)')"
  cell_problem=""
  [[ "$CELL_ID" =~ ^[a-z][a-z0-9-]{1,30}[a-z0-9]$ ]] || cell_problem="CELL_ID is not a cell id (3-32 of a-z, 0-9, '-')"
  [[ "${CELL_COUNTRY_ALIAS:-}" =~ ^([a-z]{2})?$ ]] || cell_problem="CELL_COUNTRY_ALIAS is not two lower-case letters"
  [[ "${CELL_HOME_COUNTRY:-}" =~ ^[A-Z]{2}$ ]] || cell_problem="CELL_HOME_COUNTRY is not two upper-case letters"
  [[ "${CELL_RUNS_IN:-}" =~ ^[A-Z]{2}$ ]] || cell_problem="CELL_RUNS_IN is not two upper-case letters"
  [[ "${CELL_BASE_URL:-}" =~ ^https://[a-z0-9.-]+(:[0-9]+)?$ ]] || cell_problem="CELL_BASE_URL is not an https origin"
  if [ "$cell_state" = present ]; then
    echo "keep   cell (already in cloud.toml)"
  elif [ "$cell_state" = unreadable ]; then
    echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo); [cell] not written"
  elif [ -n "$cell_problem" ]; then
    echo "warn   $cell_problem; [cell] not written"
  else
    {
      echo ""
      echo "# Which cell this deployment is (ADR-0179). Written by bootstrap.sh from deploy/cells/$CELL_ID.env."
      echo "[cell]"
      echo "cell_id = \"$CELL_ID\""
      if [ -n "${CELL_COUNTRY_ALIAS:-}" ]; then echo "country_alias = \"$CELL_COUNTRY_ALIAS\""; fi
      echo "home_country = \"$CELL_HOME_COUNTRY\""
      echo "base_url = \"$CELL_BASE_URL\""
      echo "runs_in = \"$CELL_RUNS_IN\""
    } | cloud_toml_append &&
      echo "set    cloud.toml [cell] cell_id = $CELL_ID" ||
      echo "warn   could not write $SECRETS/cloud.toml (need root or passwordless sudo); [cell] not written"
  fi
fi

# 3. NATS: JetStream, a token, and — when the deployer opts in and a certificate exists — TLS on a
#    published client port (ADR-0089, ADR-0310). The monitoring port (8222) stays internal for the
#    healthcheck, no token.
#
#    Unlike every other generated secret, this file is REWRITTEN each run, carrying the existing
#    token across. It has to be: whether the client port is TLS-wrapped follows from the TLS posture
#    and from whether secrets/tls holds a certificate yet, and both can change on a redeploy. The
#    token is the only thing in here that must survive, so it is read back and reused — and if it
#    cannot be read, the run REFUSES rather than minting a new one, because a rotated token silently
#    breaks every store's publish and the cloud's own cursor.
if [ -e "$SECRETS/nats.conf" ]; then
  NATS_TOKEN="$(sed -n 's/^  token: "\(.*\)"$/\1/p' "$SECRETS/nats.conf")"
  [ -n "$NATS_TOKEN" ] ||
    { echo "could not read the existing NATS token from $SECRETS/nats.conf. Refusing to mint a new one: that would break every store's publish and the cloud's ingest cursor. Recover the token (sudo sed -n 's/  token: //p' secrets/nats.conf) or remove the file deliberately to start fresh." >&2; exit 1; }
  NATS_TOKEN_STATE="carry"
else
  NATS_TOKEN="$(rand_hex 32)"
  NATS_TOKEN_STATE="mint"
fi

# 3a. Whether the bus is published at all (ADR-0310). Since ADR-0143 a store sends its events over
#     HTTPS and needs no broker port, so 4222 opens only for a fleet that chose NATS: NATS_PUBLIC=1.
#     The environment's value wins and is recorded; a run without one keeps the recorded value. A box
#     upgraded from before ADR-0310 has none recorded, and keeps the posture it is observed to use: a
#     bus it already published stays published when cloud.toml arms the ingest cursor (the cloud reads
#     the bus, so stores publish to it) and closes when it does not (nothing would read a store's
#     events there). A cloud.toml that cannot be read keeps the port as it was, and says so.
nats_public_is_valid() {
  case "$1" in
    0 | 1) return 0 ;;
    *) return 1 ;;
  esac
}
if [ -n "${NATS_PUBLIC:-}" ]; then
  nats_public_is_valid "$NATS_PUBLIC" ||
    { echo "NATS_PUBLIC='$NATS_PUBLIC' must be 1 (publish the event bus on 4222) or 0 (keep it closed)" >&2; exit 1; }
  NATS_PUBLIC_WHY="set from the environment"
elif [ -n "$RECORDED_NATS_PUBLIC" ]; then
  NATS_PUBLIC="$RECORDED_NATS_PUBLIC"
  nats_public_is_valid "$NATS_PUBLIC" ||
    { echo "NATS_PUBLIC='$NATS_PUBLIC' in $SECRETS/caddy.env must be 0 or 1" >&2; exit 1; }
  NATS_PUBLIC_WHY="kept"
elif [ -e "$SECRETS/nats.conf" ] && grep -q '^tls {' "$SECRETS/nats.conf"; then
  case "$(cloud_toml_state '^\[nats\]')" in
    present) NATS_PUBLIC=1; NATS_PUBLIC_WHY="upgraded: the bus was published and cloud.toml arms the ingest cursor, so it stays published" ;;
    absent) NATS_PUBLIC=0; NATS_PUBLIC_WHY="upgraded: the bus was published but cloud.toml does not arm the ingest cursor, so nothing read it; closed" ;;
    *) NATS_PUBLIC=1; NATS_PUBLIC_WHY="upgraded: the bus was published and cloud.toml could not be read, so it stays published; check it and set NATS_PUBLIC" ;;
  esac
else
  NATS_PUBLIC=0
  NATS_PUBLIC_WHY="the default: stores send their events over HTTPS"
fi
if grep -q '^NATS_PUBLIC=' "$SECRETS/caddy.env"; then
  sed -i "s/^NATS_PUBLIC=.*/NATS_PUBLIC=$NATS_PUBLIC/" "$SECRETS/caddy.env"
else
  printf 'NATS_PUBLIC=%s\n' "$NATS_PUBLIC" >> "$SECRETS/caddy.env"
fi
echo "set    caddy.env NATS_PUBLIC=$NATS_PUBLIC ($NATS_PUBLIC_WHY)"

# 3b. ADR-0089's invariant, made mechanical: the client port never opens without TLS. Publishing 4222
# makes the broker internet-facing — no proxy, no Cloudflare, no firewall in front of it by default
# — so its TLS and its token are the only things protecting the fleet's event stream. The certificate
# comes from secrets/tls (ADR-0090), and on the ACME modes tls-export.sh puts it there *after* the
# first bring-up, so a first deploy legitimately has none: leave the port closed and say why. And it
# opens only where the deployer opted in (3a).
if [ "$NATS_PUBLIC" = 1 ] && [ -s "$SECRETS/tls/fullchain.pem" ] && [ -s "$SECRETS/tls/privkey.pem" ]; then
  NATS_PUBLISH="0.0.0.0:4222"
  NATS_TLS_BLOCK=$(cat <<'EOF'

# TLS on the client port (ADR-0089). The files come from secrets/tls, which ADR-0090 made the one
# certificate path; tls-export.sh refreshes them on renewal and SIGHUPs this server, which re-reads
# its certificates on that signal. No client-certificate verification yet — there is no `verify`
# directive here and the default is off, so a store authenticates with the token above. Per-store
# client certificates are their own slice; when they land this block gains `verify_and_map: true`
# and a `ca_file` pointing at a **private** client CA, never a public one (ADR-0089, debate D25:
# a public CA there means anyone who can get a certificate from it can speak to the bus).
tls {
  cert_file: "/etc/nats/tls/fullchain.pem"
  key_file:  "/etc/nats/tls/privkey.pem"
  timeout:   5
}
EOF
)
else
  NATS_PUBLISH="127.0.0.1:4222"
  NATS_TLS_BLOCK=""
fi

cat > "$SECRETS/nats.conf" <<EOF
# NATS server config (generated by bootstrap.sh on every run; the token is carried across). Never
# commit. The client port is TLS-wrapped and published only when NATS_PUBLIC=1 (ADR-0310) and
# secrets/tls holds a certificate.
http_port: 8222
jetstream {
  store_dir: "/data"
}
authorization {
  token: "$NATS_TOKEN"
}$NATS_TLS_BLOCK
EOF
chmod 600 "$SECRETS/nats.conf"
echo "write  nats.conf ($NATS_TOKEN_STATE token, client port $NATS_PUBLISH$([ -n "$NATS_TLS_BLOCK" ] && echo ", TLS on" || echo ", TLS off"))"
if [ "$NATS_PUBLIC" = 0 ]; then
  echo "note   the event bus is not published (NATS_PUBLIC=0, ADR-0310): stores send their events over HTTPS. A fleet on NATS runs this once with NATS_PUBLIC=1."
elif [ -z "$NATS_TLS_BLOCK" ]; then
  echo "note   the event bus stays closed to the internet: no certificate in $SECRETS/tls yet."
  case "$CADDY_TLS_MODE" in
    acme-http01 | acme-dns01)
      echo "note   on the ACME modes tls-export.sh publishes it once Caddy has issued; the next bootstrap (a redeploy, or its cron run) opens the port. Expected on a first deploy."
      ;;
    byo-cert) echo "note   TLS_MODE=byo-cert: the certificate should be there. Check secrets/tls/." ;;
    external) echo "note   TLS_MODE=external issues no certificate here, so the bus needs one brought to secrets/tls/ before it can open (ADR-0090)." ;;
    *) ;;
  esac
fi
# The cloud's own ingest cursor must use the shape that matches (ADR-0310 decision 4,
# production-readiness D2): a TLS port refuses plaintext, and a closed port has no public name.
if [ -n "$NATS_TLS_BLOCK" ]; then
  if [ "$(cloud_toml_state '^url = "nats://')" = present ]; then
    echo "warn   the bus speaks TLS on 4222 now, so cloud.toml's [nats] url must be tls://:TOKEN@$CADDY_DOMAIN:4222; its nats:// url is refused as plaintext"
  fi
elif [ "$(cloud_toml_state '^url = "tls://')" = present ]; then
  echo "warn   the bus is not published, so cloud.toml's [nats] url must be nats://:TOKEN@nats:4222 over the compose network; its tls:// url cannot connect"
fi

# The bucket OTA release artifacts live in, and the name of the key that reaches it (ADR-0088).
GARAGE_BUCKET="${GARAGE_BUCKET:-pos-artifacts}"
GARAGE_KEY_NAME="${GARAGE_KEY_NAME:-pos-cloud}"

# 4. Garage single node. The rpc_secret is pre-generatable; the S3 access keys are not —
#    Garage mints those at runtime with `garage key create` when the bucket and layout are
#    set up, which lands with backups (P8d). It listens on IPv4 only: the backend network has no
#    IPv6, and on a host whose kernel has none an address of [::] stops Garage at every start.
if [ ! -e "$SECRETS/garage.toml" ]; then
  cat > "$SECRETS/garage.toml" <<EOF
# Garage single-node config (generated by bootstrap.sh; ADR-0031). Never commit.
metadata_dir = "/var/lib/garage/meta"
data_dir = "/var/lib/garage/data"
db_engine = "lmdb"
replication_factor = 1
rpc_bind_addr = "0.0.0.0:3901"
rpc_secret = "$(rand_hex 32)"

[s3_api]
s3_region = "garage"
api_bind_addr = "0.0.0.0:3900"
root_domain = ".s3.garage.local"
EOF
  chmod 600 "$SECRETS/garage.toml"
  echo "create garage.toml"
else
  echo "keep   garage.toml"
fi

# 5. Install the Caddyfile for the resolved posture, and the certificate directory every consumer
#    reads (ADR-0090). Nothing here overwrites a version-controlled file: the four per-mode files
#    under ./Caddyfile.d/ are committed and read-only to this script, and the *generated* copy lands
#    in ./secrets/. That is why the mode is legible from a filename instead of only from content.
MODE_FILE="$HERE/Caddyfile.d/$CADDY_TLS_MODE.caddy"
[ -e "$MODE_FILE" ] || { echo "missing $MODE_FILE for TLS_MODE=$CADDY_TLS_MODE" >&2; exit 1; }

mkdir -p "$SECRETS/tls"
chmod 700 "$SECRETS/tls"
if [ "$CADDY_TLS_MODE" = "byo-cert" ]; then
  # Their presence was already required in step 1b, before anything was generated. Here we only fix
  # the permissions: a brought private key arrives with whatever mode the operator's copy left.
  chmod 644 "$SECRETS/tls/fullchain.pem"
  chmod 600 "$SECRETS/tls/privkey.pem"
fi

cp "$MODE_FILE" "$SECRETS/Caddyfile"
chmod 644 "$SECRETS/Caddyfile"
echo "caddy  TLS_MODE=$CADDY_TLS_MODE for ${CADDY_DOMAIN:-unset} (from Caddyfile.d/$CADDY_TLS_MODE.caddy)"

# 5b. The Compose variables the posture implies, written to ../.env beside compose.yml. Compose
#     reads that file automatically, so a later `docker compose up -d` typed by hand reproduces the
#     same posture — without it, the port publishes would silently revert to their defaults and an
#     internet-facing :443 would reappear on a cell whose operator believes TLS terminates upstream.
#     Not a secret: it holds port bindings and image tags. Still git-ignored, since it is generated.
case "$CADDY_TLS_MODE" in
  external)
    # 443 becomes loopback-only rather than absent: Compose cannot conditionally omit a port, and a
    # 127.0.0.1 publish is the honest equivalent of not offering one. The HTTP publish is a variable
    # because a box already running the company's own proxy will not have :80 free.
    CADDY_HTTP_PUBLISH="0.0.0.0:${EXTERNAL_HTTP_PORT:-80}"
    CADDY_HTTPS_PUBLISH="127.0.0.1:443"
    ;;
  *)
    CADDY_HTTP_PUBLISH="0.0.0.0:80"
    CADDY_HTTPS_PUBLISH="0.0.0.0:443"
    ;;
esac
# The size of the cell: how much memory and CPU PostgreSQL and pos_cloud may take (sizes/<name>.env).
# The environment's CELL_SIZE wins and is recorded in .env; a run without one keeps the recorded size, so a
# redeploy never shrinks a cell. An unknown name stops here, and .env stays as it was.
RECORDED_SIZE="$(sed -n 's/^CELL_SIZE=//p' "$HERE/.env" 2>/dev/null | tail -1 || true)"
CELL_SIZE="${CELL_SIZE:-${RECORDED_SIZE:-small}}"
if ! [[ "$CELL_SIZE" =~ ^[a-z]+$ ]] || [ ! -f "$HERE/sizes/$CELL_SIZE.env" ]; then
  echo "CELL_SIZE='$CELL_SIZE' is not a size: use the name of a file in deploy/sizes, such as small, a or b" >&2
  exit 1
fi
{
  echo "# Generated by bootstrap.sh from TLS_MODE=$CADDY_TLS_MODE (ADR-0090). Not a secret; not committed."
  echo "# Compose reads this automatically, so a hand-typed \`docker compose up -d\` keeps this posture."
  echo "CADDY_HTTP_PUBLISH=$CADDY_HTTP_PUBLISH"
  echo "CADDY_HTTPS_PUBLISH=$CADDY_HTTPS_PUBLISH"
  # The event bus's client port, decided in step 3: internet-facing only when NATS_PUBLIC=1 and TLS
  # is on, loopback otherwise. compose.yml defaults to loopback, so a tree with no ./.env keeps the
  # port closed.
  echo "NATS_PUBLISH=$NATS_PUBLISH"
  # Pin the images the deploy just loaded, when it told us which. Without this a manual bring-up
  # falls back to `:local` tags that may not exist and Compose rebuilds from source on the box.
  # Written as `if`, not `[ … ] && echo`: as the last command in this group a false test would make
  # the group exit non-zero and `set -e` would abort the bootstrap.
  if [ -n "${POS_CLOUD_IMAGE:-}" ]; then echo "POS_CLOUD_IMAGE=$POS_CLOUD_IMAGE"; fi
  if [ -n "${CADDY_IMAGE:-}" ]; then echo "CADDY_IMAGE=$CADDY_IMAGE"; fi
  # The cell's home country and where its off-box backups rest (ADR-0179 C7/C8), for backup.sh to
  # compare. Countries, not secrets.
  if [[ "${CELL_HOME_COUNTRY:-}" =~ ^[A-Z]{2}$ ]]; then echo "CELL_HOME_COUNTRY=$CELL_HOME_COUNTRY"; fi
  if [[ "${BACKUP_COUNTRY:-}" =~ ^[A-Z]{2}$ ]]; then echo "BACKUP_COUNTRY=$BACKUP_COUNTRY"; fi
  echo "CELL_SIZE=$CELL_SIZE"
  sed -n '/^[A-Z_]*=/p' "$HERE/sizes/$CELL_SIZE.env"
  if [ -e "$SERVER_ENV" ]; then
    echo "COMPOSE_FILE=compose.yml:compose.servers.yml"
    sed -n '/^PRIVATE_ADDRESS=/p' "$SERVER_ENV"
  fi
} > "$HERE/.env"
chmod 644 "$HERE/.env"
echo "write  .env (http=$CADDY_HTTP_PUBLISH https=$CADDY_HTTPS_PUBLISH size=$CELL_SIZE)"

# 6. Announce the one-time super-admin setup token (ADR-0045). It was captured into SETUP_TOKEN
#    when cloud.toml was created above (step 2), so we do not re-read the file — which the chown
#    may have made unreadable to a non-root deploy user. On a re-run SETUP_TOKEN is unset (the
#    file was kept), so nothing is printed; recover it with `sudo sed -n … secrets/cloud.toml`.
if [ "$CLOUD_TOML_CREATED" = "1" ] && [ -n "${SETUP_TOKEN:-}" ]; then
  echo
  echo "================= ONE-TIME SUPER-ADMIN SETUP TOKEN ================="
  echo "  $SETUP_TOKEN"
  echo "  Once the stack is up, open https://${CADDY_DOMAIN:-<DOMAIN>}/setup in a browser, paste"
  echo "  this token, choose a password and add the code it shows to an authenticator app. Then"
  echo "  sign in at https://${CADDY_DOMAIN:-<DOMAIN>}/login. The token is void after that."
  echo "==================================================================="
  echo
else
  echo "keep   super-admin setup token (in secrets/cloud.toml; void once the first admin is enrolled)"
fi

# 7. Bring the stack up (idempotent). Skipped with POS_BOOTSTRAP_NO_UP=1 or no docker.
if [ "${POS_BOOTSTRAP_NO_UP:-0}" = "1" ]; then
  echo "skip   compose up (POS_BOOTSTRAP_NO_UP=1); run: docker compose -f \"$COMPOSE\" up -d --build"
elif command -v docker >/dev/null 2>&1; then
  if [ "${POS_BOOTSTRAP_NO_BUILD:-0}" = "1" ]; then
    # The deploy workflow sets this and POS_CLOUD_IMAGE/CADDY_IMAGE to the tags it just loaded,
    # so the box runs the prebuilt images and never rebuilds pos_cloud from source.
    echo "up     docker compose up -d (prebuilt images)"
    docker compose "${COMPOSE_FILES[@]}" up -d
  else
    echo "up     docker compose up -d --build"
    docker compose "${COMPOSE_FILES[@]}" up -d --build
  fi
else
  echo "note   docker not found; when installed, run: docker compose -f \"$COMPOSE\" up -d --build"
fi

# 7b. Wire Garage for OTA release artifacts, and record the credentials in cloud.toml (ADR-0088).
#
#     Garage mints its own S3 access keys — unlike every other secret here, they cannot be generated
#     ahead of time with `openssl rand`, because the server has to know them too. That is the *only*
#     part of this that is special. It is not a step for a person: this script already runs on the
#     box on every deploy, so it creates the layout, the bucket and the key itself.
#
#     Everything below is idempotent, but not uniformly so, and the difference matters. `garage
#     layout apply` is one-shot per version and `bucket create` is guarded by `bucket info`, so both
#     report "keep" on a redeploy. `key create` has NO such check — Garage happily mints a second key
#     under the same name — so the ONLY thing standing between a redeploy and an orphan key is the
#     `[artifacts]` guard below. That guard therefore has to be right, and until the step 2b ladder
#     reached it, it was not: it could not read a file owned by $APP_UID and reported "absent" every
#     single run.
#
#     A run that cannot reach Garage, cannot read cloud.toml, or cannot write it leaves the file
#     untouched and says so: the cloud boots fine without an [artifacts] block, with the OTA route
#     off. None of those three is worth failing a deploy for, and failing one AFTER `docker compose
#     up` has already recreated the stack is worse than not failing at all — the workflow goes red
#     over an optional feature while the box it was meant to protect is already serving.
if [ "${POS_BOOTSTRAP_NO_UP:-0}" != "1" ] && command -v docker >/dev/null 2>&1; then
  garage_cli() { docker compose "${COMPOSE_FILES[@]}" exec -T garage /garage "$@" 2>/dev/null; }

  # Both halves of this go through the step 2b ladder. The guard has to distinguish "no
  # [artifacts] block yet" from "cannot read the file at all": the second is not a licence to
  # write one. `key create` prints a secret exactly once, so minting a key this run cannot record
  # loses it permanently and leaves an orphan key holding read/write on the bucket — which is what
  # every deploy on a non-root user did until the ladder reached this block.
  artifacts_state="$(cloud_toml_state '^\[artifacts\]')"
  if [ "$artifacts_state" = present ]; then
    echo "keep   garage artifact credentials (already in cloud.toml)"
  elif [ "$artifacts_state" = unreadable ]; then
    echo "warn   could not read $SECRETS/cloud.toml (need root or passwordless sudo), so whether [artifacts] is already there is unknown"
    echo "warn   not minting a Garage key that could not be recorded; the OTA artifact route stays as it is"
  elif [ "$(cloud_toml_writer)" = none ]; then
    echo "warn   could not write $SECRETS/cloud.toml (need root or passwordless sudo); [artifacts] not written, so the OTA artifact route stays off"
    echo "warn   not minting a Garage key that could not be recorded — its secret is printed once and would be lost"
  else
    # Garage needs a moment after `up` before its RPC answers.
    garage_ready=0
    for _ in 1 2 3 4 5 6 7 8 9 10; do
      if garage_cli status >/dev/null; then garage_ready=1; break; fi
      sleep 2
    done

    if [ "$garage_ready" != "1" ]; then
      echo "warn   garage did not answer; [artifacts] not written, so the OTA artifact route stays off"
    else
      # A single-node layout, assigned once. `garage status` prints the node id in its first column;
      # `layout assign` is a no-op message on a node that already has a role, so the guard is the
      # layout version rather than the assign itself.
      node_id="$(garage_cli status | awk '/^[0-9a-f]{16}/ { print $1; exit }')"
      if [ -z "$node_id" ]; then
        echo "warn   could not read the garage node id; [artifacts] not written"
      else
        # Read whole before it is searched: `grep -q` stops at its match, which under `pipefail` made the
        # command it read from fail now and then, and a new object store was then left without a layout.
        layout="$(garage_cli layout show || true)"
        if [[ "$layout" == *"NO ROLE"* || "$layout" == *"No nodes"* ]]; then
          garage_cli layout assign -z pos -c 10G "$node_id" >/dev/null || true
          garage_cli layout apply --version 1 >/dev/null || true
          echo "create garage layout (single node, zone pos)"
        else
          echo "keep   garage layout"
        fi

        if garage_cli bucket info "$GARAGE_BUCKET" >/dev/null; then
          echo "keep   garage bucket $GARAGE_BUCKET"
        else
          garage_cli bucket create "$GARAGE_BUCKET" >/dev/null || true
          echo "create garage bucket $GARAGE_BUCKET"
        fi

        # `key create` prints the id and secret once. They are captured here and written straight
        # into cloud.toml (mode 600) — the same place the database password lives, and never echoed.
        key_out="$(garage_cli key create "$GARAGE_KEY_NAME" || true)"
        key_id="$(printf '%s\n' "$key_out" | awk -F': *' '/Key ID/ { print $2; exit }')"
        key_secret="$(printf '%s\n' "$key_out" | awk -F': *' '/Secret key/ { print $2; exit }')"

        if [ -z "$key_id" ] || [ -z "$key_secret" ]; then
          echo "warn   could not mint a garage key; [artifacts] not written"
        else
          garage_cli bucket allow --read --write "$GARAGE_BUCKET" --key "$key_id" >/dev/null || true
          {
            echo ""
            echo "# Where OTA release artifacts live (ADR-0088). Written by bootstrap.sh: Garage mints"
            echo "# its own S3 keys, so unlike the secrets above these are captured rather than generated."
            echo "[artifacts]"
            echo "endpoint = \"http://garage:3900\""
            echo "bucket = \"$GARAGE_BUCKET\""
            echo "region = \"garage\""
            echo "access_key_id = \"$key_id\""
            echo "secret_access_key = \"$key_secret\""
          } | cloud_toml_append && artifacts_written=1 || true
          if [ "${artifacts_written:-0}" = 1 ]; then
            echo "create garage artifact credentials (in secrets/cloud.toml)"
            # pos_cloud read cloud.toml when it started, above, before this block existed. Without a
            # restart a new box hosts no release and keeps no store backup until its next deploy.
            if docker compose -f "$COMPOSE" restart pos_cloud >/dev/null 2>&1; then
              echo "up     pos_cloud restarted to read them"
            else
              echo "warn   could not restart pos_cloud; run: docker compose -f \"$COMPOSE\" restart pos_cloud (until then it hosts no release and keeps no store backup)"
            fi
          else
            echo "warn   minted a Garage key but could not write it to $SECRETS/cloud.toml; the OTA artifact route stays off and the key is orphaned (garage key delete $GARAGE_KEY_NAME)"
          fi
        fi
      fi
    fi
  fi
fi

# 8. Publish the certificate to secrets/tls on the two ACME modes (ADR-0090), so the path exists
#    from the first deploy instead of only after cron's first pass. Best-effort and non-fatal: on a
#    first bring-up ACME has usually not finished yet, and "not issued yet" is the normal answer.
#    Add the cron line from docs/deploy-runbook.md so renewals keep the exported copy current — a
#    consumer that reads a stale certificate fails only when the old one expires, weeks later.
case "$CADDY_TLS_MODE" in
  acme-http01 | acme-dns01)
    chmod +x "$HERE/tls-export.sh" 2>/dev/null || true
    if "$HERE/tls-export.sh"; then
      :
    else
      echo "note   tls-export.sh did not export yet (normal on a first deploy, before ACME issues); cron picks it up"
    fi
    ;;
  *) ;;
esac

echo "done   bootstrap complete (TLS_MODE=$CADDY_TLS_MODE, trusted_proxy_hops=$TRUSTED_PROXY_HOPS)"
if [ "$CLOUD_TOML_CREATED" = "1" ] && [ -n "${SETUP_TOKEN:-}" ]; then
  # Building or pulling the images prints more than a terminal keeps, so the token above is gone.
  echo "next   open https://${CADDY_DOMAIN:-<DOMAIN>}/setup with the setup token: sudo grep '^admin_setup_token' \"$SECRETS/cloud.toml\""
fi
