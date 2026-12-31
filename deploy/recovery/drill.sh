#!/usr/bin/env bash
# deploy/recovery/drill.sh — proves each week that the copies recover (ADR-0388). It names this moment in
# the WAL, recovers to it in a scratch database beside the running one, from the second place alone, and
# compares every table. The scratch database has its own volumes and no port, and is removed at the end.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"

only_on_the_master
require_remote
pg_running || die "PostgreSQL is not running"
exec 7>"$STATE/drill.lock"
flock -n 7 || { say busy "another drill is running"; exit 0; }

scratch="${COMPOSE_PROJECT_NAME:-pos-cloud}-drill"
beside() { COMPOSE_PROJECT_NAME="$scratch" "$@"; }
remove_scratch() { beside compose --progress quiet down -v --remove-orphans >/dev/null 2>&1 || true; }
work="$(mktemp -d "$STATE/drill.XXXXXX")"
passed=0
finish() {
  remove_scratch
  rm -rf "$work"
  if [ "$passed" = 1 ]; then
    date +%s > "$STATE/drilled"
    record_health backup_drill '{"interval_secs":604800,"ok":true}'
  else
    record_health backup_drill '{"interval_secs":604800,"ok":false}' || true
  fi
}
trap finish EXIT

# The scratch copy needs as much room as the database, on the disk the running one lives on.
read -r size < <(sql "SELECT (sum(pg_database_size(oid)) / 1024)::bigint FROM pg_database")
read -r free < <(in_pg df -Pk "$PGDATA_DIR" </dev/null | awk 'NR == 2 { print $4 }')
[ "$free" -gt $((size * 2)) ] || die "the drill needs $((size * 2 / 1024)) MB free and there are $((free / 1024)) MB"

# Per table its row count, and a sum over the rows that does not depend on their order.
sql "SELECT string_agg(format('SELECT %L, count(*), coalesce(sum(hashtextextended(t::text, 0)::numeric), 0) FROM %s t',
       c.oid::regclass::text, c.oid::regclass), ' UNION ALL ' ORDER BY c.oid::regclass::text)
     FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE c.relkind = 'r' AND n.nspname NOT IN ('pg_catalog', 'information_schema')" > "$work/query"
[ -s "$work/query" ] || die "the database has no tables"
digest() { sql "$(cat "$work/query")" | sort; }

point="drill_$(date -u +%Y%m%d%H%M%S)"
digest > "$work/before"
sql "SELECT pg_create_restore_point('$point'), pg_switch_wal()" >/dev/null
digest > "$work/after"
# The segment that holds the point must have been archived before it can be shipped.
for _ in $(seq 60); do
  if [ -z "$(in_pg sh -c "ls $PGDATA_DIR/pg_wal/archive_status/ | grep '\.ready$' || true" </dev/null)" ]; then break; fi
  sleep 1
done
SHIP_WAIT=300 "$DEPLOY/recovery/ship-wal.sh"

remove_scratch
beside "$DEPLOY/recovery/restore.sh" --database "$(database_id)" --to-point "$point"
beside digest > "$work/restored"

# A table nobody wrote to around the point must be the same, row for row. One that was written to is
# somewhere between the two readings.
join -t'|' -a1 -a2 -e missing -o 0,1.2,1.3,2.2,2.3 "$work/before" "$work/after" |
  join -t'|' -a1 -a2 -e missing -o 0,1.2,1.3,1.4,1.5,2.2,2.3 - "$work/restored" |
  awk -F'|' '
    $2 == $4 && $3 == $5 { if ($6 == $2 && $7 == $3) { same++; next } }
    $2 != $4 || $3 != $5 { low = $2 < $4 ? $2 : $4; high = $2 < $4 ? $4 : $2
      if ($6 != "missing" && $6 + 0 >= low + 0 && $6 + 0 <= high + 0) { moving++; next } }
    { print "differs  " $1 ": " $2 " rows before, " $4 " after, " $6 " recovered"; bad++ }
    END { print "compared " same + 0 " tables row for row, " moving + 0 " that were being written, " bad + 0 " differ"; exit bad > 0 }' ||
  die "the recovered database is not the one that was copied"
passed=1
say drill "passed"
