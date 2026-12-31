#!/usr/bin/env bash
# deploy/recovery/ship-wal.sh — sends the archived WAL to the second place, and only then deletes it here
# (ADR-0388). Run each minute from cron; safe to run at any time.
#
# A segment leaves this server's disk only after its copy was fetched back, decrypted and compared.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"

only_on_the_master
require_remote
# One at a time: a base backup waits for its turn, cron's next minute has nothing to add.
exec 9>"$STATE/ship.lock"
flock -w "${SHIP_WAIT:-0}" 9 || { say busy "another run is shipping"; exit 0; }

mine="$(place)"
[[ "$mine" =~ $STAMP ]] || die "this server has no base backup yet: run recovery/install.sh"
# Asked even when nothing waits: a server that another one was recovered from may have little to say.
database="$(remote_root)/$(database_id)"
require_newest_place "$database" "$mine"
waiting() { in_pg ls -1 "$ARCHIVE" </dev/null | grep -E "$WAL_NAME" | sort || true; }
names="$(waiting)"
if [ -z "$names" ]; then date +%s > "$STATE/shipped"; exit 0; fi
wal="$database/$mine/wal"
rclone mkdir "$wal"

stage="$(mktemp -d "$STATE/ship.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
sent=0
while [ -n "$names" ]; do
  # A few at a time, so that catching up after a long cut needs little of a disk that is nearly full.
  mapfile -t batch < <(head -n 32 <<<"$names")
  rm -rf "${stage:?}"/*
  for name in "${batch[@]}"; do
    folder="$stage/wal/${name:0:16}"
    mkdir -p "$folder"
    in_pg gzip -nc "$ARCHIVE/$name" </dev/null > "$folder/$name.gz"
  done
  rclone check --download --one-way "$stage/wal" "$wal" \
    --missing-on-dst "$stage/missing" --differ "$stage/differ" >/dev/null 2>&1 || true
  if [ -s "$stage/differ" ]; then
    echo differs > "$STATE/problem"
    die "the second place holds other contents under $(head -1 "$stage/differ"). Nothing was replaced or deleted"
  fi
  if [ -s "$stage/missing" ]; then
    rclone copy --immutable --files-from-raw "$stage/missing" --no-traverse "$stage/wal" "$wal"
  fi
  rclone check --download --one-way "$stage/wal" "$wal" >/dev/null 2>&1 ||
    die "a copy could not be read back as it was sent; nothing was deleted here"
  in_pg rm -- "${batch[@]/#/$ARCHIVE/}" </dev/null
  sent=$((sent + ${#batch[@]}))
  names="$(waiting)"
done
rm -f "$STATE/problem"
date +%s > "$STATE/shipped"
say shipped "$sent WAL files"
