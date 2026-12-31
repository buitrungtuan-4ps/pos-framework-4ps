#!/usr/bin/env bash
# Loses a server under a steady flow of sales and recovers it on an empty one, with the real compose.yml
# and the real recovery scripts (ADR-0388). Two Compose projects stand for two servers; the second place
# is an rclone `crypt` remote over a folder. Needs Docker and rclone; takes about five minutes.
#
# It proves that archiving works on a new volume, that a remote without encryption is refused, that a
# shipment that fails deletes nothing, that nothing readable leaves, what is lost and for how long the
# recovery runs, that every other row is the same, the drill, a time before a mistake, a second recovery,
# and that a server that comes back stays quiet.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
RUN="recovery-test-$$"
fails=0
ok() { printf 'ok    %s\n' "$1"; }
fail() { printf 'FAIL  %s\n' "$1" >&2; fails=$((fails + 1)); }
expect() { if [ "$2" = "$3" ]; then ok "$1 ($2)"; else fail "$1: '$2', wanted '$3'"; fi; }

server() { COMPOSE_PROJECT_NAME="$RUN-$1" "${@:2}"; }
compose() { server "$1" docker compose --progress quiet -f "$WORK/$1/deploy/compose.yml" "${@:2}"; }
sql() { compose "$1" exec -T postgres psql -X -v ON_ERROR_STOP=1 -U pos -d poscloud -Atc "$2" </dev/null; }
recovery() { server "$1" "$WORK/$1/deploy/recovery/$2" "${@:3}"; }
writer=""
cleanup() {
  [ -z "$writer" ] || kill "$writer" 2>/dev/null || true
  for one in "$WORK"/*/deploy; do
    name="$(basename "$(dirname "$one")")"
    compose "$name" down -v --remove-orphans >/dev/null 2>&1 || true
    server "$name-drill" docker compose --progress quiet -f "$one/compose.yml" down -v >/dev/null 2>&1 || true
  done
  rm -rf "$WORK"
}
trap cleanup EXIT

export RCLONE_CONFIG="$WORK/rclone.conf" CRON_DIR="$WORK/cron"
mkdir -p "$WORK/remote" "$CRON_DIR"
rclone config create plain alias remote="$WORK/remote" >/dev/null
rclone config create sealed crypt remote="$WORK/remote" password="$(rclone obscure recovery-test)" >/dev/null

# new_server NAME — a copy of deploy/ with the secrets the database needs, all of them made up.
new_server() {
  mkdir -p "$WORK/$1"
  tar -C "$HERE/.." --exclude=./secrets --exclude=./.env -cf - . | { mkdir "$WORK/$1/deploy" && tar -C "$WORK/$1/deploy" -xf -; }
  mkdir -p "$WORK/$1/deploy/secrets"
  printf 'POSTGRES_USER=pos\nPOSTGRES_PASSWORD=test\nPOSTGRES_DB=poscloud\n' > "$WORK/$1/deploy/secrets/pos.env"
  printf 'RCLONE_REMOTE=sealed:cell\n' > "$WORK/$1/deploy/secrets/backup.env"
  touch "$WORK/$1/deploy/secrets/caddy.env"
}
start_database() {
  compose "$1" up -d --no-deps postgres
  for _ in $(seq 60); do if sql "$1" 'SELECT 1' >/dev/null 2>&1; then return; fi; sleep 1; done
  echo "the database of $1 did not start" >&2; exit 1
}
# Every sale the database confirmed, with the second it was confirmed in: the truth the recovery is held to.
sell() {
  local n=0
  while true; do
    n=$((n + 1))
    if sql "$1" "INSERT INTO sales (id, body) VALUES ($n, md5('$n') || ' readable-marker') RETURNING id" >/dev/null 2>&1; then
      echo "$n $(date +%s)" >> "$WORK/confirmed"
    fi
    sleep 0.1
  done
}
rows() { sql "$1" "SELECT count(*), coalesce(sum(hashtextextended(t::text, 0)::numeric), 0) FROM $2 t ${3:-}"; }

new_server one
start_database one
for file in "$HERE"/../../crates/adapters/store-postgres/migrations/0*.sql; do
  compose one exec -T postgres psql -X -q -v ON_ERROR_STOP=1 -U pos -d poscloud < "$file" >/dev/null
done
sql one "CREATE TABLE sales (id bigint PRIMARY KEY, body text NOT NULL, at timestamptz NOT NULL DEFAULT clock_timestamp());
  CREATE TABLE menu AS SELECT g AS id, md5(g::text) AS name FROM generate_series(1, 20000) g" >/dev/null

echo "== before anything is set up"
sql one 'SELECT pg_switch_wal()' >/dev/null
sleep 2
expect "nothing is archived where nothing ships" "$(compose one exec -T postgres sh -c 'ls /wal-archive | wc -l')" 0
sed -i 's/sealed:/plain:/' "$WORK/one/deploy/secrets/backup.env"
if recovery one install.sh > "$WORK/out" 2>&1; then fail "a remote without encryption is refused"
elif grep -q 'not a crypt remote' "$WORK/out" && [ -z "$(ls "$WORK/remote")" ]; then ok "a remote without encryption is refused, and nothing was sent"
else fail "the refusal does not say why: $(cat "$WORK/out")"; fi
sed -i 's/plain:/sealed:/' "$WORK/one/deploy/secrets/backup.env"

echo "== continuous backup on, sales running"
recovery one install.sh
expect "the cron file runs all three jobs" "$(grep -cE 'ship-wal|base-backup|drill' "$CRON_DIR/pos-cloud-recovery")" 3
sell one & writer=$!
sleep 5
sql one 'SELECT pg_switch_wal()' >/dev/null; sleep 2
mv "$WORK/remote" "$WORK/remote.gone"; touch "$WORK/remote"
waiting="$(compose one exec -T postgres sh -c 'ls /wal-archive | wc -l')"
if recovery one ship-wal.sh >/dev/null 2>&1; then fail "a shipment to a place that is gone fails"; else ok "a shipment to a place that is gone fails"; fi
expect "and it deleted nothing" "$([ "$(compose one exec -T postgres sh -c 'ls /wal-archive | wc -l')" -ge "$waiting" ] && [ "$waiting" -gt 0 ] && echo kept)" kept
rm "$WORK/remote"; mv "$WORK/remote.gone" "$WORK/remote"
recovery one ship-wal.sh
if grep -rqa 'readable-marker\|poscloud' "$WORK/remote"; then fail "something readable left the server"; else ok "nothing readable left the server"; fi

echo "== the drill"
if recovery one drill.sh; then ok "the drill passes while sales run"; else fail "the drill"; fi
expect "the cloud can read that it did" "$(sql one "SELECT detail->>'ok' FROM task_health WHERE task = 'backup_drill'")" true
if recovery one check.sh; then ok "all keeps up"; else fail "the check: $(cat "$WORK/one/backups/recovery/status.json")"; fi

echo "== a mistake, and then the server is lost"
sleep 3
before_mistake="$(date -u '+%Y-%m-%d %H:%M:%S+00')"
sleep 2
sql one 'DELETE FROM menu WHERE id <= 5000' >/dev/null
# As cron does it, each minute, while the sales go on; the server is lost late in a minute, the worst time.
until_loss=$((SECONDS + ${LOSE_AFTER:-170}))
while [ $((SECONDS + 60)) -lt "$until_loss" ]; do recovery one ship-wal.sh; sleep 60; done
recovery one ship-wal.sh
while [ "$SECONDS" -lt "$until_loss" ]; do sleep 1; done
compose one kill postgres
lost_at="$(date +%s)"
kill "$writer"; wait "$writer" 2>/dev/null || true; writer=""
# The dead server's disk is kept only as the truth to compare with; the recovery never sees it.

new_server two
recovery two restore.sh
took=$(($(date +%s) - lost_at))
recovered="$(sql two 'SELECT max(id) FROM sales')"
confirmed="$(tail -1 "$WORK/confirmed" | cut -d' ' -f1)"
newest="$(awk -v n="$recovered" '$1 == n { print $2 }' "$WORK/confirmed")"
echo "MEASURED recovered in $took s; $((confirmed - recovered)) of $confirmed confirmed sales lost, the newest $((lost_at - newest)) s of them"
if [ $((lost_at - newest)) -le 300 ]; then ok "less than five minutes are lost"; else fail "more than five minutes are lost"; fi
expect "the hold on e-invoices stands" "$(sql two 'SELECT count(*) FROM einvoice_hold')" 1
expect "a second recovery onto it is refused" "$(recovery two restore.sh 2>&1 | grep -c 'FAILED')" 1

echo "== every row, against the disk of the lost server"
start_database one
expect "sales" "$(rows two sales)" "$(rows one sales "WHERE id <= $recovered")"
for table in menu $(sql one "SELECT tablename FROM pg_tables WHERE schemaname = 'public' AND tablename NOT IN ('sales', 'menu', 'task_health', 'einvoice_hold') ORDER BY 1"); do
  if [ "$(rows two "$table")" != "$(rows one "$table")" ]; then fail "table $table differs"; fi
done
ok "every other table was compared"

echo "== the new server ships for itself, and the old one that came back does not"
recovery two install.sh
if recovery one ship-wal.sh > "$WORK/out" 2>&1; then sleep 65; recovery one ship-wal.sh > "$WORK/out" 2>&1 || true; fi
if grep -q 'another server was recovered from this one' "$WORK/out"; then ok "the old server sends nothing more"; else fail "the old server: $(cat "$WORK/out")"; fi
compose one down -v

echo "== back to before the mistake, on a third server"
new_server three
recovery three restore.sh --at "$before_mistake"
expect "the deleted rows are back" "$(sql three 'SELECT count(*) FROM menu')" 20000

echo "== only what no kept copy needs is deleted"
printf 'BASE_KEEP=1\n' >> "$WORK/two/deploy/secrets/backup.env"
sql two 'INSERT INTO sales (id, body) SELECT g, md5(g::text) FROM generate_series(900001, 900100) g' >/dev/null
recovery two base-backup.sh
expect "one place, one base backup" "$(rclone lsf -R --files-only sealed:cell | grep -c '/ready$')" 1
compose two down -v
new_server four
recovery four restore.sh
expect "and it still recovers, a second time" "$(sql four 'SELECT count(*) FROM sales WHERE id > 900000')" 100

[ "$fails" -eq 0 ] || { echo "$fails check(s) failed" >&2; exit 1; }
echo "all recovery checks passed"
