#!/usr/bin/env bash
# deploy/doctor.sh — check a VPS is ready for bootstrap.sh, and say how to fix what is not.
#
# Read-only: it writes nothing, generates nothing and starts nothing, so it is safe to run as often
# as you like, before the first bootstrap and after a failed one. It reads the same inputs
# bootstrap.sh reads — DOMAIN, TLS_MODE, ACME_EMAIL, CF_DNS_API_TOKEN from the environment, or from
# secrets/caddy.env on a box that has bootstrapped before — and checks, in order:
#
#   1. the host: Docker, the Compose plugin, memory, disk, the clock, root or passwordless sudo;
#   2. the inputs: a host name (not a URL), a known TLS_MODE, and what that mode needs;
#   3. the network: DOMAIN resolves, to this box, and :80/:443 are free for Caddy;
#   4. a box that has run bootstrap.sh before: who can read secrets/cloud.toml.
#
# Each line is `ok`, `warn` (works, but read it) or `FAIL` (bootstrap or the certificate will not
# work), and every warn or FAIL line is followed by `fix:` with what to do. Exit 0 when nothing
# failed, 1 otherwise. It never contacts a host other than DOMAIN itself.
#
#   DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com ./doctor.sh
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
SECRETS="$HERE/secrets"
PROC="${POS_DOCTOR_PROC:-/proc}"   # a test points this at a fixture
APP_UID=10001                       # MUST match deploy/Dockerfile and bootstrap.sh.

fails=0
warns=0
ok() { printf 'ok    %s\n' "$1"; }
warn() { printf 'warn  %s\n      fix: %s\n' "$1" "$2"; warns=$((warns + 1)); }
bad() { printf 'FAIL  %s\n      fix: %s\n' "$1" "$2"; fails=$((fails + 1)); }
have() { command -v "$1" >/dev/null 2>&1; }

# A value from the environment, else from secrets/caddy.env (a re-run keeps the box's posture).
caddy_env() {
  [ -r "$SECRETS/caddy.env" ] || return 0
  sed -n "s/^$1=//p" "$SECRETS/caddy.env" | tail -1
}
DOMAIN="${DOMAIN:-$(caddy_env DOMAIN)}"
TLS_MODE="${TLS_MODE:-$(caddy_env TLS_MODE)}"
TLS_MODE="${TLS_MODE:-acme-http01}"
ACME_EMAIL="${ACME_EMAIL:-$(caddy_env ACME_EMAIL)}"
CF_DNS_API_TOKEN="${CF_DNS_API_TOKEN:-$(caddy_env CF_DNS_API_TOKEN)}"

# This box's own IPv4 addresses, one per line.
local_ipv4() {
  if have ip; then ip -4 -o addr show 2>/dev/null | awk '{ sub(/\/.*/, "", $4); print $4 }'
  elif have hostname; then hostname -I 2>/dev/null | tr ' ' '\n' | grep -E '^[0-9.]+$'
  fi
}
is_private() { [[ "$1" =~ ^(10\.|127\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.|169\.254\.|100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])\.) ]]; }

echo "== host"
if ! have docker; then
  bad "docker is not installed" "install Docker Engine for your distribution: https://docs.docker.com/engine/install/"
elif ! docker info >/dev/null 2>&1; then
  bad "docker is installed but this user cannot reach the daemon" \
    "start it (sudo systemctl enable --now docker) and run as root, or add this user to the docker group (sudo usermod -aG docker \$USER) and log in again"
else
  ok "docker daemon reachable"
  if docker compose version >/dev/null 2>&1; then
    ok "docker compose plugin ($(docker compose version --short 2>/dev/null || echo present))"
  else
    bad "the docker compose plugin is missing (the old docker-compose v1 is not enough)" \
      "install it: sudo apt-get install docker-compose-plugin (or your distribution's equivalent)"
  fi
fi

mem_kib="$(awk '/^MemTotal:/ { print $2 }' "$PROC/meminfo" 2>/dev/null)"
if [ -n "$mem_kib" ]; then
  mem_mib=$((mem_kib / 1024))
  if [ "$mem_mib" -lt 1400 ]; then
    bad "${mem_mib} MiB of memory; the stack's four backends are capped at about 1.4 GB" \
      "use a VPS with at least 2 GB, or add swap (fallocate -l 2G /swapfile && mkswap /swapfile && swapon /swapfile)"
  elif [ "$mem_mib" -lt 3700 ] && [ "${POS_BOOTSTRAP_NO_BUILD:-0}" != "1" ]; then
    warn "${mem_mib} MiB of memory: enough to run, too little to compile pos_cloud on this box: one compiler process alone takes about 2.6 GB" \
      "deploy with the GitHub Actions deploy workflow, which builds in CI and runs prebuilt images (POS_BOOTSTRAP_NO_BUILD=1), or build on a box with 4 GB"
  else
    ok "${mem_mib} MiB of memory"
  fi
fi

if have df; then
  free_kib="$(df -Pk "$HERE" 2>/dev/null | awk 'NR == 2 { print $4 }')"
  if [ -n "$free_kib" ]; then
    free_gib=$((free_kib / 1024 / 1024))
    if [ "$free_gib" -lt 5 ]; then
      bad "${free_gib} GiB free on the disk holding $HERE" "free space or grow the disk; images, the database and its WAL archive need room (10 GiB or more)"
    elif [ "$free_gib" -lt 10 ]; then
      warn "${free_gib} GiB free on the disk holding $HERE" "plan for growth: the WAL archive and daily dumps accumulate until shipped off-box"
    else
      ok "${free_gib} GiB free disk"
    fi
  fi
fi

if have timedatectl; then
  case "$(timedatectl show -p NTPSynchronized --value 2>/dev/null)" in
    yes) ok "clock synchronised" ;;
    no) warn "the clock is not synchronised" "enable time sync (sudo timedatectl set-ntp true): sign-in codes and certificates both depend on the time" ;;
    *) ;;
  esac
fi

if [ "$(id -u)" = 0 ]; then
  ok "running as root"
elif have sudo && sudo -n true 2>/dev/null; then
  ok "passwordless sudo available"
else
  warn "not root and no passwordless sudo" \
    "run bootstrap.sh as root or give this user passwordless sudo: it hands secrets/cloud.toml to uid $APP_UID, the user pos_cloud runs as"
fi

echo "== inputs"
case "$TLS_MODE" in
  acme-http01 | acme-dns01 | byo-cert | external) ok "TLS_MODE=$TLS_MODE" ;;
  *) bad "TLS_MODE='$TLS_MODE' is not a known posture" "use one of acme-http01 (the default), acme-dns01, byo-cert, external (deploy/README.md, TLS)" ;;
esac

suggest_sslip() {
  local addr
  for addr in $(local_ipv4); do
    is_private "$addr" || { printf '%s.sslip.io' "${addr//./-}"; return; }
  done
  printf '<public-ip-with-dashes>.sslip.io'
}

domain_ok=0
if [ -z "$DOMAIN" ]; then
  bad "DOMAIN is not set" "set DOMAIN to your host name, or with no domain of your own use DOMAIN=$(suggest_sslip)"
elif [[ "$DOMAIN" == *://* || "$DOMAIN" == */* || "$DOMAIN" == *:* ]]; then
  bad "DOMAIN='$DOMAIN' is not a bare host name" "drop the scheme, port and path: DOMAIN=$(printf '%s' "$DOMAIN" | sed -E 's#^[a-z]+://##; s#[:/].*##')"
elif ! [[ "$DOMAIN" =~ ^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$ && "$DOMAIN" == *.* ]]; then
  bad "DOMAIN='$DOMAIN' is not a lower-case host name" "use the fully qualified name, in lower case, e.g. cloud.example.com"
else
  ok "DOMAIN=$DOMAIN"
  domain_ok=1
fi

case "$TLS_MODE" in
  acme-http01 | acme-dns01)
    if [[ "$ACME_EMAIL" == ?*@?*.?* ]]; then ok "ACME_EMAIL set"; else
      bad "ACME_EMAIL is missing or not an address" "set ACME_EMAIL=you@example.com: the certificate authority sends expiry notices there"
    fi
    ;;
esac
if [ "$TLS_MODE" = acme-dns01 ] && [ -z "$CF_DNS_API_TOKEN" ]; then
  bad "TLS_MODE=acme-dns01 without CF_DNS_API_TOKEN" "create a Cloudflare API token with Zone:DNS:Edit on this one zone, or use TLS_MODE=acme-http01"
fi
if [ "$TLS_MODE" = byo-cert ]; then
  for f in fullchain.pem privkey.pem; do
    if [ -s "$SECRETS/tls/$f" ]; then ok "secrets/tls/$f present"; else
      bad "TLS_MODE=byo-cert and secrets/tls/$f is missing or empty" "install the certificate chain and key there (mode 600), then run bootstrap.sh"
    fi
  done
  if [ -s "$SECRETS/tls/fullchain.pem" ] && have openssl; then
    if ! openssl x509 -noout -checkend 0 -in "$SECRETS/tls/fullchain.pem" >/dev/null 2>&1; then
      bad "secrets/tls/fullchain.pem has expired or cannot be read" "install a current certificate"
    elif [ "$domain_ok" = 1 ] && ! openssl x509 -noout -checkhost "$DOMAIN" -in "$SECRETS/tls/fullchain.pem" 2>/dev/null | grep -q 'does match'; then
      bad "secrets/tls/fullchain.pem is not issued for $DOMAIN" "install a certificate whose names include $DOMAIN"
    else
      ok "certificate is current and names $DOMAIN"
    fi
  fi
fi

echo "== network"
if [ "$domain_ok" = 1 ] && have getent; then
  resolved="$(getent ahostsv4 "$DOMAIN" 2>/dev/null | awk '{ print $1 }' | sort -u)"
  # An sslip.io name carries its own address, so it can be checked even where DNS cannot.
  if [ -z "$resolved" ] && [[ "$DOMAIN" =~ ^([0-9]{1,3})-([0-9]{1,3})-([0-9]{1,3})-([0-9]{1,3})\.sslip\.io$ ]]; then
    resolved="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}.${BASH_REMATCH[4]}"
  fi
  if [ -z "$resolved" ]; then
    bad "$DOMAIN does not resolve" "create an A record for $DOMAIN pointing at this box, or use DOMAIN=$(suggest_sslip)"
  elif [ "$TLS_MODE" = external ]; then
    ok "$DOMAIN resolves to $(echo "$resolved" | tr '\n' ' ')(TLS_MODE=external: it should be the upstream terminator)"
  elif printf '%s\n' "$resolved" | grep -qxF -f <(local_ipv4) 2>/dev/null; then
    ok "$DOMAIN resolves to this box ($(echo "$resolved" | tr '\n' ' ' | sed 's/ $//'))"
  else
    warn "$DOMAIN resolves to $(echo "$resolved" | tr '\n' ' ')which is not an address on this box's interfaces" \
      "expected behind a cloud NAT (AWS, GCP, Oracle): compare with the public IP in your provider's console. Otherwise fix the DNS record, or the certificate will not issue"
  fi
fi

if [ "$TLS_MODE" != external ] && have ss; then
  caddy_up=0
  if have docker && docker compose -f "$HERE/compose.yml" ps --status running --services 2>/dev/null | grep -x caddy >/dev/null; then caddy_up=1; fi
  for port in 80 443; do
    if [ -z "$(ss -Hltn "sport = :$port" 2>/dev/null)" ]; then
      ok ":$port is free for Caddy"
    elif [ "$caddy_up" = 1 ]; then
      ok ":$port is held by this stack's Caddy"
    else
      bad "something else listens on :$port" "find it (sudo ss -ltnp 'sport = :$port') and stop it — often nginx or apache: sudo systemctl disable --now nginx"
    fi
  done
  if [ "$TLS_MODE" = acme-http01 ]; then
    echo "      note: the certificate authority must reach :80 and :443 from the internet — open both in the provider's firewall or security group"
  fi
fi

echo "== existing secrets"
if [ ! -e "$SECRETS/cloud.toml" ]; then
  ok "no secrets/ yet: bootstrap.sh will generate them on its first run"
else
  owner="$(stat -c %u "$SECRETS/cloud.toml" 2>/dev/null)"
  mode="$(stat -c %a "$SECRETS/cloud.toml" 2>/dev/null)"
  if [ "$owner" = "$APP_UID" ] && [ "$mode" = 600 ]; then
    ok "secrets/cloud.toml is uid $APP_UID mode 600"
  else
    warn "secrets/cloud.toml is uid ${owner:-?} mode ${mode:-?}, not uid $APP_UID mode 600" \
      "re-run bootstrap.sh as root or with passwordless sudo, which sets both; pos_cloud cannot read it otherwise"
  fi
fi

echo
if [ "$fails" -gt 0 ]; then
  echo "doctor: $fails problem(s) to fix and $warns warning(s). Fix the FAIL lines and run ./doctor.sh again."
  exit 1
fi
# Every input this run checked, so the line can be pasted as it is. The token is a secret: named, not shown.
next="DOMAIN=$DOMAIN"
[ "$TLS_MODE" = acme-http01 ] || next="$next TLS_MODE=$TLS_MODE"
[ -z "$ACME_EMAIL" ] || next="$next ACME_EMAIL=$ACME_EMAIL"
[ "$TLS_MODE" != acme-dns01 ] || next="$next CF_DNS_API_TOKEN=<your token>"
echo "doctor: ready ($warns warning(s)). Next: $next ./bootstrap.sh"
