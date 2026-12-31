#!/usr/bin/env bash
# deploy/recovery/check.sh — says each minute whether the copies keep up (ADR-0388). What it finds goes to
# the cloud's own health table, which opens the console alert, and BACKUP_HEARTBEAT_URL is called only while
# all is well: a server that is gone says nothing, and the service behind that address alerts on the silence.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"

only_on_the_master
reasons=()
now="$(date +%s)"
since() { echo $((now - $(cat "$STATE/$1" 2>/dev/null || echo 0))); }

[ -z "$(remote_problem)" ] || reasons+=(remote_refused)
[ -n "$(place)" ] || reasons+=(not_archiving)
if [ ! -e "$STATE/based" ]; then reasons+=(no_base_backup)
elif [ "$(since based)" -gt $((${BASE_BEHIND_HOURS:-26} * 3600)) ]; then reasons+=(base_backup_old); fi
behind=$((${WAL_BEHIND_MINUTES:-5} * 60))
oldest="$(in_pg find "$ARCHIVE" -maxdepth 1 -type f -name '0*' ! -name '*.part' -printf '%T@\n' </dev/null | sort -n | head -1)"
if [ -n "$oldest" ] && [ $((now - ${oldest%.*})) -gt "$behind" ]; then reasons+=(wal_waiting)
elif [ "$(since shipped)" -gt "$behind" ]; then reasons+=(shipping_stopped); fi
case "$(cat "$STATE/problem" 2>/dev/null || true)" in
  superseded) reasons+=(another_server_took_over) ;;
  differs) reasons+=(copy_differs) ;;
esac
if [ -n "$(objects_waiting)" ]; then reasons+=(objects_not_restored)
elif [ -e "$STATE/objects.vanished" ]; then reasons+=(objects_vanished)
elif [ "$(since objects)" -gt 3600 ]; then reasons+=(objects_not_copied); fi
drilled="$(since drilled)"
if [ ! -e "$STATE/drilled" ]; then drilled="$(since installed)"; fi
[ "$drilled" -le $((${DRILL_BEHIND_DAYS:-8} * 86400)) ] || reasons+=(drill_old)
used="$(in_pg df -P "$PGDATA_DIR" "$ARCHIVE" </dev/null | awk 'NR > 1 { sub("%", "", $5); if ($5 + 0 > most) most = $5 + 0 } END { print most + 0 }')"
[ "$used" -lt "${DISK_WARN_PCT:-80}" ] || reasons+=(disk_filling)
if pg_running; then
  [ "$(sql "SELECT last_failed_time IS NULL OR last_failed_time < coalesce(last_archived_time, '-infinity') FROM pg_stat_archiver" || echo f)" = t ] ||
    reasons+=(archiving_fails)
  [ "$(sql "SELECT current_setting('synchronous_standby_names') = '' OR EXISTS (SELECT 1 FROM pg_stat_replication
    WHERE state = 'streaming' AND sync_state = 'sync')" || echo f)" = t ] || reasons+=(standby_lost)
  if [ "$(sql "SELECT to_regclass('einvoice_hold') IS NOT NULL" || echo f)" = t ] &&
    [ "$(sql 'SELECT count(*) FROM einvoice_hold' || echo 0)" != 0 ]; then reasons+=(einvoices_held); fi
else
  reasons+=(database_down)
fi

list="$(printf '"%s",' "${reasons[@]+"${reasons[@]}"}")"
if [ "${#reasons[@]}" -eq 0 ]; then list=""; ok=true; else list="${list%,}"; ok=false; fi
printf '{"at":%s,"ok":%s,"disk_pct":%s,"reasons":[%s]}\n' "$now" "$ok" "$used" "$list" > "$STATE/status.json"
record_health cloud_backup "{\"interval_secs\":60,\"ok\":$ok,\"disk_pct\":$used,\"reasons\":[$list]}" ||
  { ok=false; say warn "the cloud's health table could not be written"; }

if [ "$ok" = true ]; then
  if [ -n "${BACKUP_HEARTBEAT_URL:-}" ]; then curl -fsS -m 10 -o /dev/null "$BACKUP_HEARTBEAT_URL" || say warn "the heartbeat address did not answer"; fi
  exit 0
fi
die "the copies do not keep up: ${reasons[*]:-unknown}"
