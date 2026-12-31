#!/usr/bin/env bash
# deploy/recovery/base-backup.sh — the physical copy the WAL is replayed onto (ADR-0388), once a day.
#
# It streams from PostgreSQL to the second place without resting on this disk, is fetched back and
# compared, and counts only once a `ready` file says so. Then what no kept copy needs is deleted there.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"
keep="${BASE_KEEP:-7}"
[[ "$keep" =~ ^[1-9][0-9]*$ ]] || die "BASE_KEEP='$keep' is not a number of base backups"

only_on_the_master
require_remote
pg_running || die "PostgreSQL is not running"
exec 8>"$STATE/base.lock"
flock -n 8 || { say busy "another base backup is running"; exit 0; }

stamp="$(stamp_now)"
database="$(remote_root)/$(database_id)"
mine="$(place)"
if [ -z "$mine" ]; then
  mine="$stamp"
  require_newest_place "$database" "$mine"
  in_pg sh -c "echo $mine > $PLACE_FILE && chown postgres:postgres $PLACE_FILE" </dev/null
  say base "this server ships to $mine from now on"
fi
[[ "$mine" =~ $STAMP ]] || die "$PLACE_FILE does not name a place"
require_newest_place "$database" "$mine"

base="$database/$mine/base"
work="$(mktemp -d "$STATE/base.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkfifo "$work/pipe"
# Hands a stream on, and writes its SHA-256 to the file $1.
digest() {
  sha256sum < "$work/pipe" > "$1" &
  local hashing=$!
  tee "$work/pipe"
  wait "$hashing"
}

say base "copying the database as $stamp"
compose exec -T postgres pg_basebackup -U "$POSTGRES_USER" -D - -Ft -X none -c fast --label="$stamp" </dev/null |
  gzip -1 | digest "$work/sent" | rclone --log-level ERROR rcat "$base/$stamp/base.tar.gz"
say base "reading it back"
rclone cat "$base/$stamp/base.tar.gz" | digest "$work/back" | tar -xzO backup_label > "$work/label"
cmp -s "$work/sent" "$work/back" || die "what came back is not what was sent; the copy is not marked ready"
start="$(sed -n 's/^START WAL LOCATION: .*(file \([0-9A-F]\{24\}\))$/\1/p' "$work/label")"
[ -n "$start" ] || die "the copy names no first WAL segment"

# pg_basebackup returned only once the copy's own segments were archived; without them it never opens.
SHIP_WAIT=600 "$DEPLOY/recovery/ship-wal.sh"
printf 'start_wal=%s\nended_at=%s\nsha256=%s\n' "$start" "$(date +%s)" "$(cut -d' ' -f1 "$work/sent")" > "$work/ready"
rclone copyto "$work/ready" "$base/$stamp/ready"
date +%s > "$STATE/based"
say base "$stamp is ready"

# Deletes what no kept copy needs, and only below this database's own folder.
mapfile -t ready < <(ready_bases "$database/$mine")
[ "${ready[0]:-}" = "$stamp" ] || die "the second place does not list the copy just made; nothing was deleted there"
kept=("${ready[@]:0:$keep}")
while read -r old; do
  [[ "$old" =~ $STAMP && "$old" < "$stamp" && " ${kept[*]} " != *" $old "* ]] || continue
  rclone purge "$base/$old" </dev/null
  say prune "base $old"
done < <(remote_folders "$base")

oldest="$(rclone cat "$base/${kept[-1]}/ready" | sed -n 's/^start_wal=//p')"
[[ "$oldest" =~ ^[0-9A-F]{24}$ ]] || die "the oldest kept copy names no WAL segment; no WAL was deleted"
# The first eight characters are the timeline; the rest is the position, which only grows.
rclone lsf -R --files-only "$database/$mine/wal" | awk -F/ -v from="${oldest:8}" \
  '$2 ~ /^[0-9A-F]+\./ && $2 !~ /history/ && substr($2, 9, 16) < from' > "$work/old"
if [ -s "$work/old" ]; then
  rclone delete --files-from-raw "$work/old" "$database/$mine/wal"
  say prune "$(wc -l < "$work/old") WAL files older than ${kept[-1]}"
fi
# The place of the server this one was recovered from, once this one reaches as far back as it may and
# has fetched its objects.
if [ "${#kept[@]}" -ge "$keep" ] && [ -z "$(objects_waiting)" ]; then
  while read -r old; do
    [[ "$old" =~ $STAMP && "$old" < "$mine" ]] || continue
    rclone purge "$database/$old" </dev/null
    say prune "the earlier server's copies, $old"
  done < <(remote_folders "$database")
fi
