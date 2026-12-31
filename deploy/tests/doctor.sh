#!/usr/bin/env bash
# Runs deploy/doctor.sh against shimmed hosts: a ready box, and one of each mistake an operator makes
# most, asserting the verdict, the exit status and that a fix is named. The shims stand in for the
# commands whose answers describe the host (docker, getent, ip, ss, timedatectl); the doctor itself
# runs unmodified from a copy of deploy/, and must write nothing there.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
fails=0
fail() { printf 'FAIL  %s\n' "$1" >&2; fails=$((fails + 1)); }
pass() { printf 'ok    %s\n' "$1"; }

mkdir -p "$WORK/deploy" "$WORK/bin" "$WORK/proc"
cp "$HERE/../doctor.sh" "$HERE/../compose.yml" "$WORK/deploy/"

# shim NAME BODY — a command answering as BODY says.
shim() { printf '#!/bin/sh\n%s\n' "$2" > "$WORK/bin/$1"; chmod +x "$WORK/bin/$1"; }
healthy() {
  shim docker 'case "$1 $2" in "info "*) exit 0 ;; "compose version") echo 2.29.1 ;; *) exit 0 ;; esac'
  shim getent 'echo "198.51.100.7    STREAM $2"'
  shim ip 'echo "2: eth0    inet 198.51.100.7/24 brd 198.51.100.255 scope global eth0"'
  shim ss 'exit 0'
  shim timedatectl 'echo yes'
  printf 'MemTotal:        4028000 kB\n' > "$WORK/proc/meminfo"
}
# run NAME EXPECTED_EXIT GREP [ENV...] — run the doctor with ENV, check its exit and that GREP matches.
run() {
  local name="$1" want="$2" pattern="$3"; shift 3
  local out rc=0
  out="$(cd "$WORK" && env PATH="$WORK/bin:$PATH" POS_DOCTOR_PROC="$WORK/proc" "$@" bash deploy/doctor.sh 2>&1)" || rc=$?
  if [ "$rc" = "$want" ] && printf '%s\n' "$out" | grep -q -- "$pattern"; then pass "$name"; else
    fail "$name (exit $rc, wanted $want; pattern '$pattern')"; printf '%s\n' "$out" | sed 's/^/      /' >&2
  fi
}
good=(DOMAIN=cloud.example.com ACME_EMAIL=ops@example.com)

healthy
run "D1 a ready box passes and names the next command" 0 'Next: DOMAIN=cloud.example.com ACME_EMAIL=ops@example.com ./bootstrap.sh' "${good[@]}"
run "D2 a URL in DOMAIN is refused with the bare host" 1 'fix: drop the scheme.*DOMAIN=cloud.example.com$' DOMAIN=https://cloud.example.com/ ACME_EMAIL=ops@example.com
run "D3 no DOMAIN suggests this box's sslip.io name" 1 'DOMAIN=198-51-100-7.sslip.io' ACME_EMAIL=ops@example.com
run "D4 acme-dns01 without a token fails" 1 'FAIL  TLS_MODE=acme-dns01 without CF_DNS_API_TOKEN' "${good[@]}" TLS_MODE=acme-dns01
run "D5 an unknown TLS_MODE fails" 1 "FAIL  TLS_MODE='letsencrypt'" "${good[@]}" TLS_MODE=letsencrypt
run "D6 a missing ACME_EMAIL fails" 1 'FAIL  ACME_EMAIL is missing' DOMAIN=cloud.example.com
run "D7 byo-cert without files fails" 1 'FAIL  TLS_MODE=byo-cert and secrets/tls/fullchain.pem' DOMAIN=cloud.example.com TLS_MODE=byo-cert

shim getent 'echo "203.0.113.50    STREAM $2"'
run "D8 DNS pointing elsewhere warns, naming the NAT case" 0 'warn  cloud.example.com resolves to 203.0.113.50' "${good[@]}"
shim getent 'exit 2'
run "D9 a name that does not resolve fails" 1 'FAIL  cloud.example.com does not resolve' "${good[@]}"
run "D10 an sslip.io name is checked from its own address" 0 'ok    198-51-100-7.sslip.io resolves to this box' DOMAIN=198-51-100-7.sslip.io ACME_EMAIL=ops@example.com
healthy

shim ss 'echo "LISTEN 0 511 0.0.0.0:80 0.0.0.0:*"'
run "D11 a port held by another server fails" 1 'FAIL  something else listens on :80' "${good[@]}"
shim docker 'case "$1 $2" in "info "*) exit 0 ;; "compose version") echo 2.29.1 ;; "compose -f") echo caddy ;; *) exit 0 ;; esac'
run "D12 a port held by this stack's Caddy passes" 0 ":80 is held by this stack's Caddy" "${good[@]}"
healthy

shim docker 'case "$1" in info) exit 1 ;; *) exit 0 ;; esac'
run "D13 an unreachable daemon fails with the group fix" 1 'usermod -aG docker' "${good[@]}"
healthy
shim docker 'case "$1 $2" in "info "*) exit 0 ;; "compose version") exit 1 ;; *) exit 0 ;; esac'
run "D14 a missing Compose plugin fails" 1 'FAIL  the docker compose plugin is missing' "${good[@]}"
healthy

printf 'MemTotal:        1000000 kB\n' > "$WORK/proc/meminfo"
run "D15 too little memory fails" 1 'FAIL  976 MiB of memory' "${good[@]}"
printf 'MemTotal:        1700000 kB\n' > "$WORK/proc/meminfo"
run "D16 enough to run but not to build warns" 0 'warn  1660 MiB of memory' "${good[@]}"
run "D17 ... and not with prebuilt images" 0 'ok    1660 MiB of memory' "${good[@]}" POS_BOOTSTRAP_NO_BUILD=1
printf 'MemTotal:        2097152 kB\n' > "$WORK/proc/meminfo"
run "D20 2 GB is too little to build" 0 'warn  2048 MiB of memory' "${good[@]}"
healthy
mkdir -p "$WORK/deploy/secrets/tls"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj /CN=cloud.example.com \
  -keyout "$WORK/deploy/secrets/tls/privkey.pem" -out "$WORK/deploy/secrets/tls/fullchain.pem" 2>/dev/null
run "D21 the next command keeps the TLS posture" 0 'Next: DOMAIN=cloud.example.com TLS_MODE=byo-cert ./bootstrap.sh' DOMAIN=cloud.example.com TLS_MODE=byo-cert
rm -r "$WORK/deploy/secrets"
run "D22 the next command names the DNS token and never shows it" 0 'CF_DNS_API_TOKEN=<your token>' "${good[@]}" TLS_MODE=acme-dns01 CF_DNS_API_TOKEN=not-shown
shim timedatectl 'echo no'
run "D18 an unsynchronised clock warns" 0 'warn  the clock is not synchronised' "${good[@]}"
healthy

if [ -e "$WORK/deploy/secrets" ] || [ -e "$WORK/deploy/.env" ]; then fail "D19 the doctor writes nothing"; else pass "D19 the doctor writes nothing"; fi

printf '\n'
if [ "$fails" = 0 ]; then echo "deploy/tests/doctor.sh: all checks passed"; else echo "$fails check(s) failed" >&2; exit 1; fi
