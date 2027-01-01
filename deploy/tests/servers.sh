#!/usr/bin/env bash
# A cell of two servers (ADR-0389), with the real compose.yml, bootstrap.sh, server.sh and pos_cloud: one
# joins, each is lost under a steady flow of sales, a person takes over, the old one comes back. Two
# Compose projects stand for two servers, each with a private address of its own on this machine's
# loopback; a server that loses its power also loses that address, so that it is silent and does not refuse.
# Needs root, Docker, and POS_CLOUD_IMAGE, an image with pos_cloud. Takes about ten minutes.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
: "${POS_CLOUD_IMAGE:?name an image with pos_cloud, built from deploy/Dockerfile}"
export POS_CLOUD_IMAGE CADDY_IMAGE="${CADDY_IMAGE:-caddy:2.8.4}" POS_BOOTSTRAP_NO_BUILD=1
WORK="$(mktemp -d)"
RUN="servers-test-$$"
declare -A ADDRESS=([one]=10.99.0.1 [two]=10.99.0.2)
# Not 80: something else on this machine may serve there.
PORT=18080
fails=0
ok() { printf 'ok    %s\n' "$1"; }
fail() { printf 'FAIL  %s\n' "$1" >&2; fails=$((fails + 1)); }
expect() { if [ "$2" = "$3" ]; then ok "$1 ($2)"; else fail "$1: '$2', wanted '$3'"; fi; }

on() { COMPOSE_PROJECT_NAME="$RUN-$1" CRON_DIR="$WORK/$1" "${@:2}"; }
server() { on "$1" "$WORK/$1/deploy/server.sh" "${@:2}"; }
compose() {
  local files=(-f "$WORK/$1/deploy/compose.yml")
  if [ -e "$WORK/$1/deploy/secrets/server.env" ]; then files+=(-f "$WORK/$1/deploy/compose.servers.yml"); fi
  on "$1" docker compose --progress quiet "${files[@]}" "${@:2}"
}
sql() { compose "$1" exec -T postgres psql -X -v ON_ERROR_STOP=1 -U pos -d poscloud -Atc "$2" </dev/null; }

declare -A watcher=()
jobs_of_the_test=()
watch() { # what cron does on that server
  ( while true; do WATCH_FOR=20 server "$1" watch >> "$WORK/$1/watch.log" 2>&1 || true; sleep 1; done ) &
  watcher[$1]=$!
}
unwatch() { kill "${watcher[$1]}" 2>/dev/null || true; pkill -f "$WORK/$1/deploy/server.sh watch" 2>/dev/null || true; }
power_off() {
  unwatch "$1"
  ip addr del "${ADDRESS[$1]}/32" dev lo
  compose "$1" kill >/dev/null 2>&1
}
power_on() {
  ip addr add "${ADDRESS[$1]}/32" dev lo
  compose "$1" start >/dev/null 2>&1 || true
  watch "$1"
}
cleanup() {
  for one in "${jobs_of_the_test[@]}"; do kill "$one" 2>/dev/null || true; done
  for one in one two; do
    [ -z "${watcher[$one]:-}" ] || unwatch "$one"
    [ ! -d "$WORK/$one" ] || compose "$one" down -v --remove-orphans >/dev/null 2>&1 || true
    ip addr del "${ADDRESS[$one]}/32" dev lo 2>/dev/null || true
  done
  docker network rm "$RUN" >/dev/null 2>&1 || true
  docker rm -f "$RUN-till" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

new_server() { # a copy of deploy/ that publishes on its own address, as a server of its own would
  mkdir -p "$WORK/$1/deploy"
  tar -C "$HERE/.." --exclude=./secrets --exclude=./.env -cf - . | tar -C "$WORK/$1/deploy" -xf -
  sed -i "s/^\( *CADDY_HTTP_PUBLISH=\"\)[0-9.]*:/\1${ADDRESS[$1]}:180/; s/^\( *CADDY_HTTPS_PUBLISH=\"\)[0-9.]*:/\1${ADDRESS[$1]}:18/; s/^\( *NATS_PUBLISH=\"\)[0-9.]*:/\1${ADDRESS[$1]}:/; s/\"\[::\]:39/\"0.0.0.0:39/" "$WORK/$1/deploy/bootstrap.sh"
  ip addr add "${ADDRESS[$1]}/32" dev lo
}

# What a browser and a store see, twice a second, through a name with both addresses: a read, a write of
# a store without a key (401 where writes are taken), and a sale that counts only if it was confirmed.
call() { curl -s -o /dev/null -m 4 --connect-timeout 2 -w '%{http_code}' --resolve "cell.test:$PORT:10.99.0.1,10.99.0.2" "$@" || true; }
look() {
  while true; do
    printf '%s read=%s write=%s\n' "$(date +%s)" "$(call "http://cell.test:$PORT/ready")" \
      "$(call -X POST -H 'content-type: application/json' -d '{}' "http://cell.test:$PORT/sync/stores/x/heartbeat")" >> "$WORK/seen"
    sleep 0.5
  done
}
sell() { # as pos_cloud reaches PostgreSQL: both servers named, the one that takes writes chosen
  local n=0
  while true; do
    n=$((n + 1))
    if timeout 6 docker exec -e PGPASSWORD="$PASSWORD" "$RUN-till" psql -X -Atc "INSERT INTO sales VALUES ($n, now())" \
      "host=10.99.0.1,10.99.0.2 user=pos dbname=poscloud connect_timeout=2 target_session_attrs=read-write" >/dev/null 2>&1; then
      echo "$n $(date +%s)" >> "$WORK/confirmed"
    fi
    sleep 0.2
  done
}
now() { date +%s; }
# after TIME PATTERN — seconds from TIME until a line that matches PATTERN was seen after it.
after() { awk -v from="$1" -v want="$2" '$1 > from && $0 ~ want { print $1 - from; exit }' "$WORK/seen"; }
until_seen() { for _ in $(seq "$3"); do if [ -n "$(after "$1" "$2")" ]; then return; fi; sleep 1; done; fail "nothing like '$2' within $3 s"; }
# sold TIME — seconds from TIME until the first sale confirmed after it.
sold() { for _ in $(seq 60); do if awk -v from="$1" '$2 > from { print $2 - from; found = 1; exit } END { exit !found }' "$WORK/confirmed"; then return; fi; sleep 1; done; echo none; }
none_lost() { # SERVER
  # The list first: a sale confirmed while the server is asked would look lost.
  cut -d' ' -f1 "$WORK/confirmed" | sort > "$WORK/promised"
  sql "$1" 'SELECT id FROM sales ORDER BY 1' | sort > "$WORK/held"
  expect "every confirmed sale is on $1" "$(comm -23 "$WORK/promised" "$WORK/held" | wc -l)" 0
}

echo "== one server"
new_server one
on one env DOMAIN=cell.test TLS_MODE=external "$WORK/one/deploy/bootstrap.sh" > "$WORK/one.log" 2>&1 || { tail -20 "$WORK/one.log" >&2; exit 1; }
PASSWORD="$(sed -n 's/^POSTGRES_PASSWORD=//p' "$WORK/one/deploy/secrets/pos.env")"
docker run -d --name "$RUN-till" --entrypoint sleep postgres:16.4-bookworm infinity >/dev/null
for _ in $(seq 90); do if [ "$(call "http://cell.test:$PORT/ready")" = 200 ]; then break; fi; sleep 1; done
expect "it serves" "$(call "http://cell.test:$PORT/ready")" 200
sql one 'CREATE TABLE sales (id bigint PRIMARY KEY, at timestamptz NOT NULL)' >/dev/null
if server one share 10.99.0.1 > "$WORK/out" 2>&1; then fail "sharing needs the word that the network is trusted"; fi
expect "sharing needs the word that the network is trusted" "$(grep -c PRIVATE_NETWORK_TRUSTED "$WORK/out")" 1
PRIVATE_NETWORK_TRUSTED=1 server one share 10.99.0.1
watch one
look & jobs_of_the_test+=($!)
sell & jobs_of_the_test+=($!)
sleep 5

echo "== a second one joins"
new_server two
docker run --rm --user 0 -v "$WORK/one/deploy/secrets:/work" -w /work --entrypoint pos-cloud "$POS_CLOUD_IMAGE" \
  keys bundle --out bundle.pkb cloud.toml pos.env caddy.env garage.toml > "$WORK/bundle.txt"
passphrase="$(grep -oE '([0-9A-Z]{4}-){7}[0-9A-Z]{4}' "$WORK/bundle.txt")"
began="$(now)"
PRIVATE_NETWORK_TRUSTED=1 server two join 10.99.0.1 --bundle "$WORK/one/deploy/secrets/bundle.pkb" --address 10.99.0.2 <<<"$passphrase"
echo "MEASURED joined in $(($(now) - began)) s"
watch two
server two status
expect "it confirms every write" "$(sql one 'SELECT sync_state FROM pg_stat_replication')" sync
expect "it serves by itself" "$(curl -s -o /dev/null -w '%{http_code}' -H 'Host: cell.test' "http://10.99.0.2:$PORT/ready")" 200

echo "== the standby loses its power"
at="$(now)"
power_off two
until_seen "$at" 'read=200 write=503' 40
echo "MEASURED writes refused after $(after "$at" 'write=503') s; reads go on"
sleep 8
expect "no read failed while writes were refused" "$(awk -v from="$at" '$1 > from + 6 && !/read=200/' "$WORK/seen" | wc -l)" 0
at="$(now)"
power_on two
until_seen "$at" 'write=401' 90
echo "MEASURED the first sale confirmed $(sold "$at") s after it came back"

echo "== it is lost for longer, and a person lets the master go on alone"
power_off two
sleep 10
at="$(now)"
server one alone
until_seen "$at" 'write=401' 30
echo "MEASURED the first sale confirmed $(sold "$at") s after 'alone'"
sleep 3
power_on two
sleep 5
server two rejoin
expect "it confirms every write again" "$(sql one 'SELECT sync_state FROM pg_stat_replication')" sync

echo "== the master loses its power, and a person takes over"
at="$(now)"
power_off one
sleep 10
if server two take-over > "$WORK/out" 2>&1; then fail "a silent master is not taken over without a word"; fi
expect "a silent master is not taken over without a word" "$(grep -c 'Switch it off' "$WORK/out")" 1
took="$(now)"
server two take-over --old-server-is-off
echo "MEASURED the first sale confirmed $(sold "$took") s after 'take-over', which was given $((took - at)) s after the loss"
until_seen "$took" 'read=200' 60
echo "MEASURED reads served again $(after "$took" 'read=200') s after 'take-over'"
echo "what a client saw, second by second from the loss:"
awk -v from="$at" '$1 >= from && $1 <= from + 40 { line = $2 " " $3; if (line != last) print "  +" $1 - from " s  " line; last = line }' "$WORK/seen"
sleep 5
none_lost two

echo "== the old master comes back"
at="$(now)"
power_on one
for _ in $(seq 60); do if [ -e "$WORK/one/backups/recovery/fenced" ]; then break; fi; sleep 1; done
expect "it stops by itself" "$(cat "$WORK/one/backups/recovery/fenced" 2>/dev/null | grep -c 'took over')" 1
echo "MEASURED stopped $(($(now) - at)) s after it came back"
server one rejoin
expect "it is the standby now" "$(sql one 'SELECT pg_is_in_recovery()')" t

echo "== a planned change of master, as for an upgrade"
at="$(now)"
server one take-over
sleep 20
echo "MEASURED the longest time between two confirmed sales was $(awk -v from="$at" '$2 >= from - 2 { if (last && $2 - last > gap) gap = $2 - last; last = $2 } END { print gap }' "$WORK/confirmed") s"
none_lost one
for _ in $(seq 60); do if [ -e "$WORK/two/backups/recovery/fenced" ]; then break; fi; sleep 1; done
server two rejoin

echo "== the standby leaves for good"
server two leave
expect "nobody is waited for" "$(sql one 'SHOW synchronous_standby_names')" ""
none_lost one
echo "MEASURED $(wc -l < "$WORK/confirmed") sales confirmed in all"

[ "$fails" -eq 0 ] || { echo "$fails check(s) failed" >&2; exit 1; }
echo "all server checks passed"
