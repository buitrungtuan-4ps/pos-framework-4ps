#!/usr/bin/env bash
# tools/test-store/walk.sh — walks docs/guides/set-up-a-test-store.md on this machine, unattended.
#
#   tools/test-store/walk.sh
#
# A cloud from deploy/bootstrap.sh, a store PC (a container running systemd), a till, a kitchen screen and
# a guest's phone (three browsers), and a printer (a socket that keeps what it is sent). It sets one
# Vietnamese store up through the console, sells for a day with the network pulled and the store server
# killed in the middle, closes the shift and compares the console's figures with the till's. Everything is
# made up, invoices reach the sandbox only, and all it made is removed at the end.
#
# Needs Docker with Compose, Rust, Node 22, pnpm, openssl, ports 80 and 443 free, and root (the store PC's
# container is privileged, because systemd runs in it). About 20 minutes the first time, for the release
# builds; WALK_POS_CLOUD and WALK_POS_EDGE name binaries already built. POS_UI_CHROMIUM names a browser when
# Playwright's own is not installed. WALK_KEEP=1 leaves everything up to look at. Not run by CI.
#
# It cannot try: a certificate from Let's Encrypt (it makes its own), the deploy and release workflows,
# Windows, POS Desktop, a tablet, or a real printer.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/pos-walk.XXXXXX")"
export COMPOSE_PROJECT_NAME="pos-walk-$$"
export WALK_STORE_PC="$COMPOSE_PROJECT_NAME-store" WALK_DIR="$WORK"
say() { printf '\n== %s\n' "$1"; }

cleanup() {
  [ "${WALK_KEEP:-0}" = 1 ] && { echo "kept: $WORK, project $COMPOSE_PROJECT_NAME, container $WALK_STORE_PC"; return; }
  docker rm -f -v "$WALK_STORE_PC" >/dev/null 2>&1 || true
  [ -f "$WORK/deploy/.env" ] && docker compose -f "$WORK/deploy/compose.yml" down -v >/dev/null 2>&1 || true
  docker image rm "$COMPOSE_PROJECT_NAME-cloud" "$COMPOSE_PROJECT_NAME-store-pc" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

for tool in docker openssl node pnpm python3; do
  command -v "$tool" >/dev/null || { echo "$tool is needed" >&2; exit 1; }
done

say "the two programs"
if [ -z "${WALK_POS_CLOUD:-}" ] || [ -z "${WALK_POS_EDGE:-}" ]; then
  (cd "$ROOT/ui" && pnpm install --frozen-lockfile && pnpm rules && pnpm build) >/dev/null
  (cd "$ROOT/dashboard" && pnpm install --frozen-lockfile && pnpm build) >/dev/null
  (cd "$ROOT" && cargo build --release --locked -p pos-cloud && cargo build --release --locked -p pos-edge)
  target="${CARGO_TARGET_DIR:-$ROOT/target}/release"
fi
cloud_binary="${WALK_POS_CLOUD:-${target:-}/pos-cloud}"
export WALK_POS_EDGE="${WALK_POS_EDGE:-${target:-}/pos-edge}"
[ -d "$ROOT/ui/node_modules" ] || (cd "$ROOT/ui" && pnpm install --frozen-lockfile) >/dev/null

say "the images"
# The binaries were built here, so both images are the newest Ubuntu LTS's: its C library is the one a
# release is linked against.
mkdir "$WORK/cloud" "$WORK/store-pc"
cp "$cloud_binary" "$WORK/cloud/pos-cloud"
cat > "$WORK/cloud/Dockerfile" <<'DOCKER'
FROM ubuntu:24.04
COPY pos-cloud /usr/local/bin/pos-cloud
USER 10001:10001
ENV RUST_LOG=info
ENTRYPOINT ["/usr/local/bin/pos-cloud"]
DOCKER
cat > "$WORK/store-pc/Dockerfile" <<'DOCKER'
FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      systemd systemd-sysv dbus iproute2 fonts-dejavu-core && rm -rf /var/lib/apt/lists/*
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
DOCKER
docker build -q -t "$COMPOSE_PROJECT_NAME-cloud" "$WORK/cloud" >/dev/null
docker build -q --network host -t "$COMPOSE_PROJECT_NAME-store-pc" "$WORK/store-pc" >/dev/null

say "the cloud: doctor.sh, then bootstrap.sh"
address="$(ip -4 route get 192.0.2.1 | sed -n 's/.* src \([0-9.]*\).*/\1/p')"
export WALK_ADDRESS="$address" WALK_DOMAIN="${address//./-}.sslip.io"
cp -R "$ROOT/deploy" "$WORK/deploy"
rm -rf "$WORK/deploy/secrets" "$WORK/deploy/.env"
mkdir -p "$WORK/deploy/secrets/tls"
openssl req -x509 -newkey rsa:2048 -nodes -days 3 -subj "/CN=Walk test CA" -keyout "$WORK/ca.key" -out "$WORK/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=$WALK_DOMAIN" -keyout "$WORK/deploy/secrets/tls/privkey.pem" -out "$WORK/csr" 2>/dev/null
printf 'subjectAltName=DNS:%s\n' "$WALK_DOMAIN" > "$WORK/san"
openssl x509 -req -in "$WORK/csr" -CA "$WORK/ca.pem" -CAkey "$WORK/ca.key" -CAcreateserial -days 3 \
  -extfile "$WORK/san" -out "$WORK/deploy/secrets/tls/fullchain.pem" 2>/dev/null
export DOMAIN="$WALK_DOMAIN" TLS_MODE=byo-cert
"$WORK/deploy/doctor.sh" > "$WORK/doctor.log" || { cat "$WORK/doctor.log" >&2; exit 1; }
tail -1 "$WORK/doctor.log"
POS_BOOTSTRAP_NO_BUILD=1 POS_CLOUD_IMAGE="$COMPOSE_PROJECT_NAME-cloud" CADDY_IMAGE=caddy:2.8.4 \
  "$WORK/deploy/bootstrap.sh" > "$WORK/bootstrap.log" 2>&1 || { tail -30 "$WORK/bootstrap.log" >&2; exit 1; }
grep -q '^\[artifacts\]' "$WORK/deploy/secrets/cloud.toml" || { echo "the cloud has no object store: $WORK/bootstrap.log" >&2; exit 1; }

say "the store PC"
docker run -d --name "$WALK_STORE_PC" --hostname storepc --privileged --cgroupns=private \
  --tmpfs /run --tmpfs /tmp --add-host "$WALK_DOMAIN:$address" "$COMPOSE_PROJECT_NAME-store-pc" >/dev/null

say "the walk"
node "$ROOT/tools/test-store/walk.mjs"
