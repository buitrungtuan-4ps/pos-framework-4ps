# shellcheck shell=bash
# deploy/recovery/lib.sh — what the recovery scripts share (ADR-0388). Sourced, never run.
#
# Settings come from secrets/backup.env, which the deployer writes and nothing here changes:
#   RCLONE_REMOTE         an rclone `crypt` remote and folder, `name:folder` (required, ADR-0276)
#   BASE_KEEP             base backups kept off the server (7)
#   WAL_BEHIND_MINUTES    how long a WAL segment may wait before that is an alert (5)
#   BASE_BEHIND_HOURS     how old the last base backup may be (26)
#   DRILL_BEHIND_DAYS     how old the last good drill may be (8)
#   DISK_WARN_PCT         how full the database's disk may be (80)
#   BACKUP_HEARTBEAT_URL  called each minute while all is well; the service behind it alerts on silence
#
# Where the copies rest, below RCLONE_REMOTE:
#   cloud-recovery/<database identifier>/<place>/base/<time>/{base.tar.gz,ready}
#   cloud-recovery/<database identifier>/<place>/wal/<256 segments each>/<segment>.gz
#   cloud-recovery/<database identifier>/<place>/{objects,removed/<day>}/<what the object store holds>
# A place belongs to one server. A server that was recovered starts its own, so no name is written twice.
set -euo pipefail
umask 077

DEPLOY="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
set -a
# shellcheck source=/dev/null
if [ -s "$DEPLOY/secrets/pos.env" ]; then . "$DEPLOY/secrets/pos.env"
elif [ "${JOINING:-0}" = 0 ]; then echo "FAILED   secrets/pos.env is not here: open the key bundle into secrets/ first" >&2; exit 1; fi
# shellcheck source=/dev/null
if [ -e "$DEPLOY/secrets/backup.env" ]; then . "$DEPLOY/secrets/backup.env"; fi
set +a
STATE="${BACKUP_DIR:-$DEPLOY/../backups}/recovery"
mkdir -p "$STATE"

PGDATA_DIR=/var/lib/postgresql/data
ARCHIVE=/wal-archive
# Holds the name of this server's place. Without it compose.yml's archive_command archives nothing.
PLACE_FILE="$ARCHIVE/.shipping"
# Names, below the remote, whose objects a recovered server still has to fetch.
OBJECTS_WAITING="$ARCHIVE/.objects-waiting"
# For sed on cloud.toml: prints the [artifacts] table, and takes it out while every other table stays.
ARTIFACTS_PRINT='/^\[artifacts\]/,/^\[/p'
ARTIFACTS_DROP='/^\[artifacts\]/,/^\[/{/^\[artifacts\]/d;/^\[/!d}'
# A segment, a timeline's history, or the note a base backup leaves among the segments.
WAL_NAME='^([0-9A-F]{24}(\.[0-9A-F]{8}\.backup)?|[0-9A-F]{8}\.history)$'
STAMP='^[0-9]{8}T[0-9]{6}Z$'

say() { printf '%-8s %s\n' "$1" "$2"; }
die() { printf 'FAILED   %s\n' "$1" >&2; exit 1; }
stamp_now() { date -u +%Y%m%dT%H%M%SZ; }

compose() {
  local files=(-f "$DEPLOY/compose.yml")
  # A server of a cell of two (ADR-0389) also answers the other one. A drill's scratch copy never does.
  if [ -e "$DEPLOY/secrets/server.env" ] && [[ "${COMPOSE_PROJECT_NAME:-}" != *-drill ]]; then
    files+=(-f "$DEPLOY/compose.servers.yml")
  fi
  docker compose "${files[@]}" "$@"
}
pg_running() { [ -n "$(compose ps --status running -q postgres 2>/dev/null)" ]; }

# Runs a command beside the database's volumes, whether or not PostgreSQL is up: a server whose disk
# filled has a stopped database and an archive that must still be shipped to free it.
in_pg() {
  if pg_running; then
    compose exec -T postgres "$@"
  else
    local program="$1"; shift
    compose --progress quiet run --rm --no-deps -T --entrypoint "$program" postgres "$@"
  fi
}
sql() { compose exec -T postgres psql -X -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Atc "$1" </dev/null; }
database_id() { in_pg pg_controldata -D "$PGDATA_DIR" </dev/null | sed -n 's/^Database system identifier: *//p'; }

# Why the configured remote may not be used, or nothing when it may. Only the remote's type is read:
# `rclone config show` would print its keys.
remote_problem() {
  command -v rclone >/dev/null 2>&1 || { echo "rclone is not installed"; return; }
  [ -n "${RCLONE_REMOTE:-}" ] || { echo "RCLONE_REMOTE is not set in secrets/backup.env"; return; }
  local name="${RCLONE_REMOTE%%:*}" type
  type="$(rclone listremotes --long 2>/dev/null | awk -v n="$name:" '$1 == n { print $2 }')"
  [ "$type" = crypt ] ||
    echo "the remote '$name' is ${type:-not in the rclone configuration}, not a crypt remote, so what it holds would not be encrypted (ADR-0276)"
}
# In a cell of two servers (ADR-0389) only the master copies: a standby would open a place of its own, and the
# master would take that for a server that was recovered from it.
only_on_the_master() {
  if pg_running && [ "$(sql 'SELECT pg_is_in_recovery()' 2>/dev/null || true)" = t ]; then exit 0; fi
}
require_remote() { local why; why="$(remote_problem)"; [ -z "$why" ] || die "$why"; }
remote_root() {
  local root="${RCLONE_REMOTE%/}"
  case "$root" in *:) printf '%scloud-recovery' "$root" ;; *) printf '%s/cloud-recovery' "$root" ;; esac
}
# The folders under $1, or nothing when there is no such folder.
remote_folders() { rclone lsf --dirs-only "$1" 2>/dev/null | tr -d / || true; }
# The base backups under $1 that were read back whole, newest first.
ready_bases() {
  rclone lsf -R --files-only --include '*/ready' "$1/base" 2>/dev/null | sed 's#/ready$##' | grep -E "$STAMP" | sort -r || true
}

# This server's place, or nothing before the first base backup.
place() { in_pg sh -c "cat $PLACE_FILE 2>/dev/null || true" </dev/null; }
objects_waiting() { in_pg sh -c "cat $OBJECTS_WAITING 2>/dev/null || true" </dev/null; }
# Stops a server that another one was recovered from: what it still writes is not the cell's any more.
require_newest_place() {
  local newest
  newest="$(remote_folders "$1" | grep -E "$STAMP" | sort | tail -1 || true)"
  [[ "$newest" > "$2" ]] || return 0
  echo superseded > "$STATE/problem"
  die "another server was recovered from this one and ships to $newest. Nothing was sent: stop this server"
}

# Writes one of the cloud's own health rows, which its alerts read. $2 is JSON made of our own words. It
# waits for no standby: a standby that is lost is one of the things to say.
record_health() {
  sql "SET synchronous_commit = local; INSERT INTO task_health (task, last_tick_at, detail)
       VALUES ('$1', (extract(epoch FROM clock_timestamp()) * 1000)::bigint, '$2')
       ON CONFLICT (task) DO UPDATE SET last_tick_at = EXCLUDED.last_tick_at, detail = EXCLUDED.detail,
         updated_at = now()" >/dev/null
}
