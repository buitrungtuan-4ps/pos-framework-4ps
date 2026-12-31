#!/usr/bin/env bash
# deploy/recovery/install.sh — turns continuous backup on for this server (ADR-0388): checks the remote,
# takes the first base backup, and writes the one cron file that does the rest. Safe to run again; run it
# again after a recovery too, which makes this server ship to a place of its own.
#
# Before it: an rclone `crypt` remote whose password and salt are kept away from this server as well, and
# RCLONE_REMOTE=<name>:<folder> in secrets/backup.env.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"

require_remote
if [ ! -e "$STATE/installed" ]; then date +%s > "$STATE/installed"; fi
"$DEPLOY/recovery/base-backup.sh"
if [ -z "$(objects_waiting)" ]; then "$DEPLOY/recovery/objects.sh" send; fi

# Each server at its own minute of the night, so that a fleet does not copy all at once.
minute=$((RANDOM % 60))
cron="$(mktemp)"
trap 'rm -f "$cron"' EXIT
cat > "$cron" <<CRON
# Written by deploy/recovery/install.sh (ADR-0388). Run that again rather than editing this.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RCLONE_CONFIG=$(rclone config file | tail -1)
* * * * * $(id -un) cd $DEPLOY/recovery && { ./ship-wal.sh; ./check.sh; } 2>&1 | logger -t pos-recovery
*/10 * * * * $(id -un) cd $DEPLOY/recovery && ./objects.sh send 2>&1 | logger -t pos-recovery
$minute 19 * * * $(id -un) cd $DEPLOY/recovery && ./base-backup.sh 2>&1 | logger -t pos-recovery
$minute 20 * * 0 $(id -un) cd $DEPLOY/recovery && nice ./drill.sh 2>&1 | logger -t pos-recovery
CRON
chmod 644 "$cron"
target="${CRON_DIR:-/etc/cron.d}/pos-cloud-recovery"
if ! cp "$cron" "$target" 2>/dev/null; then sudo -n cp "$cron" "$target"; fi
say install "wrote $target: WAL each minute, objects every ten, a base backup each day, a drill each week"
# After a recovery e-invoices are still held, which is not a fault of the copies.
"$DEPLOY/recovery/check.sh" || say note "see above; the console shows it as an alert until it is settled"
say install "continuous backup is on. Keep the crypt remote's password and salt, and the key bundle, away from this server"
