#!/usr/bin/env bash
# deploy/recovery/restore.sh — recovers the cloud database onto a server whose database is empty
# (ADR-0388), from the second place alone.
#
#   restore.sh                              to the newest minute that was shipped
#   restore.sh --at '2031-01-31 10:15+07'   to a time, before a mistake for example
#   restore.sh --to-point <name>            to a named point: what drill.sh does in its scratch database
#
# Before it: deploy/ is on this server, secrets/ was opened from the key bundle, secrets/backup.env is
# there, and rclone has the crypt remote. After it, the steps it prints.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"

at="" point="" database=""
while [ $# -gt 0 ]; do
  case "$1" in
    --at) at="${2:?--at needs a time}"; shift 2 ;;
    --to-point) point="${2:?--to-point needs a name}"; shift 2 ;;
    --database) database="${2:?--database needs an identifier}"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -z "$at" ] || [ -z "$point" ] || die "--at and --to-point are two different targets"
[[ "$point" =~ ^[a-z0-9_]*$ ]] || die "a restore point is named with a-z, 0-9 and _"
target_epoch="$(date +%s)"
if [ -n "$at" ]; then
  # Without a zone the server's own would be guessed, which is hours wrong for whoever typed it.
  [[ "$at" =~ (Z|[+-][0-9]{2}(:?[0-9]{2})?)$ ]] || die "say the time zone too, for example '2031-01-31 10:15+07'"
  target_epoch="$(date -d "$at" +%s)" || die "'$at' is not a time"
  at="$(date -u -d "@$target_epoch" '+%Y-%m-%d %H:%M:%S+00')"
fi

require_remote
began="$(date +%s)"
! pg_running || die "PostgreSQL is running here. Recovery is for a server without a database"
[ -z "$(in_pg ls -A "$PGDATA_DIR" </dev/null)" ] ||
  die "there is a database here already. Nothing was touched: recover on an empty server"

root="$(remote_root)"
if [ -z "$database" ]; then
  mapfile -t databases < <(remote_folders "$root" | grep -E '^[0-9]+$')
  [ "${#databases[@]}" -gt 0 ] || die "nothing to recover from at $root"
  [ "${#databases[@]}" -eq 1 ] || die "several databases rest at $root (${databases[*]}): choose one with --database"
  database="${databases[0]}"
fi

# The newest base that was finished before the target, looking at the newest place first.
from="" base=""
while read -r candidate; do
  while read -r stamp; do
    ready="$(rclone cat "$root/$database/$candidate/base/$stamp/ready")"
    if [ "$(sed -n 's/^ended_at=//p' <<<"$ready")" -le "$target_epoch" ]; then
      from="$root/$database/$candidate" base="$stamp"
      break 2
    fi
  done < <(ready_bases "$root/$database/$candidate")
done < <(remote_folders "$root/$database" | grep -E "$STAMP" | sort -r)
[ -n "$base" ] || die "no base backup was finished before ${at:-now}"
start="$(sed -n 's/^start_wal=//p' <<<"$ready")"
say restore "from the base backup $base, with the WAL after it"

work="$(mktemp -d "$STATE/restore.XXXXXX")"
trap 'rm -rf "$work"' EXIT
rclone lsf -R --files-only "$from/wal" | awk -F/ -v from="${start:8}" \
  '$2 ~ /history/ || substr($2, 9, 16) >= from' > "$work/list"
[ -s "$work/list" ] || die "no WAL rests beside that base backup"
mkdir "$work/wal" "$work/flat"
rclone copy --files-from-raw "$work/list" --no-traverse "$from/wal" "$work/wal"
find "$work/wal" -type f -exec mv -t "$work/flat" {} +
say restore "$(wc -l < "$work/list") WAL files fetched"

mkfifo "$work/pipe"
sha256sum < "$work/pipe" > "$work/sum" & hashing=$!
rclone cat "$from/base/$base/base.tar.gz" | tee "$work/pipe" | in_pg tar -xzf - -C "$PGDATA_DIR"
wait "$hashing"
if [ "$(cut -d' ' -f1 "$work/sum")" != "$(sed -n 's/^sha256=//p' <<<"$ready")" ]; then
  in_pg find "$PGDATA_DIR" -mindepth 1 -delete </dev/null
  die "the base backup is not the one that was marked ready; this server was emptied again"
fi
tar -C "$work/flat" -cf - . | in_pg sh -c "mkdir -p $ARCHIVE/restore && tar -xf - -C $ARCHIVE/restore"

target=""
if [ -n "$at" ]; then target="recovery_target_time = '$at'"; fi
if [ -n "$point" ]; then target="recovery_target_name = '$point'"; fi
# Compared with its own manifest before it is opened: a page that rotted is found here.
in_pg sh -c "chown -R postgres:postgres $PGDATA_DIR $ARCHIVE/restore && chmod 0700 $PGDATA_DIR &&
  gosu postgres pg_verifybackup -n -e -q $PGDATA_DIR" </dev/null ||
  die "the base backup does not match its own manifest; empty this server and try an older one with --at"
printf '%s\n' "restore_command = 'test -f $ARCHIVE/restore/%f.gz && gunzip -c $ARCHIVE/restore/%f.gz > %p'" \
  "recovery_target_action = 'promote'" "$target" |
  in_pg sh -c "cat >> $PGDATA_DIR/postgresql.auto.conf && gosu postgres touch $PGDATA_DIR/recovery.signal"

say restore "replaying"
compose --progress quiet up -d --no-deps postgres
give_up=$((began + ${RESTORE_WAIT:-14400}))
until [ "$(sql 'SELECT pg_is_in_recovery()' 2>/dev/null || true)" = f ]; do
  id="$(compose ps -a -q postgres)"
  if [ "$(docker inspect -f '{{.RestartCount}}' "$id")" -gt 0 ] || [ "$(date +%s)" -gt "$give_up" ]; then
    compose logs --no-log-prefix --tail 15 postgres >&2
    compose stop postgres >/dev/null 2>&1
    die "PostgreSQL did not finish the replay; its last words are above"
  fi
  sleep 1
done
reached="$(compose logs --no-log-prefix postgres | sed -n 's/.*last completed transaction was at log time //p' | tail -1)"
for setting in restore_command recovery_target_action recovery_target_time recovery_target_name; do
  sql "ALTER SYSTEM RESET $setting" >/dev/null
done
sql 'SELECT pg_reload_conf()' >/dev/null
in_pg rm -rf "$ARCHIVE/restore" </dev/null
# What was sent in the lost minutes is not in these tables, so nothing goes to a tax provider and no
# invoice number is given before a person has compared the two. A drill's copy sends nothing.
if [ -z "$point" ]; then
  [ "$(sql "SELECT to_regclass('einvoice_hold') IS NOT NULL")" = t ] ||
    die "this database has no einvoice_hold table, so e-invoices cannot be held; do not start the cloud on it"
  if [ -n "$(remote_folders "$from" | grep -x objects || true)" ]; then
    in_pg sh -c "echo '$database/${from##*/}' > $OBJECTS_WAITING" </dev/null
    # The keys of the old server's object store open nothing here; bootstrap.sh makes new ones.
    toml="$DEPLOY/secrets/cloud.toml"
    if [ -w "$toml" ]; then sed -i '/^\[artifacts\]/,/^\[[^a]/{/^\[[^a]/!d}' "$toml"
    else sudo -n sed -i '/^\[artifacts\]/,/^\[[^a]/{/^\[[^a]/!d}' "$toml"; fi
  fi
  sql "INSERT INTO einvoice_hold (reason) VALUES ('recovered from a backup') ON CONFLICT DO NOTHING" >/dev/null
fi
say restore "done in $(($(date +%s) - began)) s; the last write recovered is of ${reached:-the base backup itself}"
if [ -z "$point" ]; then
  cat <<'NEXT'
Next, in this order:
  1. ./recovery/install.sh   this server ships to a place of its own from now on
  2. ./bootstrap.sh          starts the rest; point the name at this server
  3. ./recovery/objects.sh restore   pictures, archives and old months of events come back
  4. docker compose exec pos_cloud pos-cloud einvoice held
     compare the numbers it prints with the provider's, then: pos-cloud einvoice release
  5. docs/deploy-runbook.md, "After a recovery": what did not come back, and who does it again
NEXT
fi
