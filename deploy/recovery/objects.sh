#!/usr/bin/env bash
# deploy/recovery/objects.sh — copies what the object store holds: menu pictures, the stores' sealed
# archives and the months of events the database no longer keeps (ADR-0388).
#
#   objects.sh send      from cron, every ten minutes: what is new goes to the second place
#   objects.sh restore   once, on a recovered server after bootstrap.sh: everything comes back
#
# An object deleted here is kept in the second place for BASE_KEEP days more, and then goes there too, so
# that what a retention rule removed does not live on in a copy. More than OBJECTS_GONE_PCT (20) percent
# gone at once is taken for a loss, and waits for a person.
set -euo pipefail
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"
keep="${BASE_KEEP:-7}"
verb="${1:-}"

only_on_the_master
require_remote
exec 6>"$STATE/objects.lock"
flock -n 6 || { say busy "another copy of the objects is running"; exit 0; }

# The [artifacts] table of cloud.toml, which only its own user and root may read.
settings="$({ cat "$DEPLOY/secrets/cloud.toml" 2>/dev/null || sudo -n cat "$DEPLOY/secrets/cloud.toml"; } |
  sed -n "$ARTIFACTS_PRINT")"
setting() { sed -n "s/^$1 *= *\"\(.*\)\"\$/\1/p" <<<"$settings"; }
bucket="$(setting bucket)"
if [ -z "$bucket" ]; then
  [ "$verb" != restore ] || die "cloud.toml has no [artifacts] yet: run bootstrap.sh first"
  date +%s > "$STATE/objects"
  exit 0
fi
address="$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$(compose ps -q garage)")"
# Given in the environment, so that the keys are in no file and in no process list.
export RCLONE_CONFIG_POSOBJECTS_TYPE=s3 RCLONE_CONFIG_POSOBJECTS_PROVIDER=Other \
  RCLONE_CONFIG_POSOBJECTS_ENDPOINT="http://$address:3900" RCLONE_CONFIG_POSOBJECTS_FORCE_PATH_STYLE=true
RCLONE_CONFIG_POSOBJECTS_REGION="$(setting region)"
RCLONE_CONFIG_POSOBJECTS_ACCESS_KEY_ID="$(setting access_key_id)"
RCLONE_CONFIG_POSOBJECTS_SECRET_ACCESS_KEY="$(setting secret_access_key)"
export RCLONE_CONFIG_POSOBJECTS_REGION RCLONE_CONFIG_POSOBJECTS_ACCESS_KEY_ID RCLONE_CONFIG_POSOBJECTS_SECRET_ACCESS_KEY
here="posobjects:$bucket"
from="$(objects_waiting)"

case "$verb" in
  send)
    [ -z "$from" ] || die "this server was recovered and its objects are not back yet: run recovery/objects.sh restore"
    mine="$(place)"
    [[ "$mine" =~ $STAMP ]] || die "this server has no base backup yet: run recovery/install.sh"
    database="$(remote_root)/$(database_id)"
    require_newest_place "$database" "$mine"
    there="$database/$mine"
    # A store that lost objects looks like one that somebody emptied, and a week later the copy would be as
    # poor as the store. So a run that would take away more than a share of the copy waits for a person.
    list() { rclone lsf -R --files-only "$1" 2>/dev/null | sort || true; }
    held="$(list "$there/objects")"
    gone="$(comm -23 <(echo "$held") <(list "$here") | grep -c . || true)"
    all="$(grep -c . <<<"$held" || true)"
    lost=0
    if [ "$gone" -gt 10 ] && [ $((gone * 100)) -gt $((all * ${OBJECTS_GONE_PCT:-20})) ]; then lost=1; fi
    # However few there were: a store with none of them is a store that lost its disk.
    if [ "$gone" -gt 0 ] && [ "$gone" = "$all" ]; then lost=1; fi
    if [ "$lost" = 1 ] && [ "${OBJECTS_GONE_ON_PURPOSE:-0}" != 1 ]; then
      echo "$gone" > "$STATE/objects.vanished"
      die "$gone of $all objects are gone from the object store. Nothing was changed in the copy. If they were deleted on purpose: OBJECTS_GONE_ON_PURPOSE=1 recovery/objects.sh send"
    fi
    rm -f "$STATE/objects.vanished"
    rclone sync --use-server-modtime --backup-dir "$there/removed/$(date -u +%Y%m%d)" "$here" "$there/objects"
    oldest="$(date -u -d "$keep days ago" +%Y%m%d)"
    while read -r day; do
      if [[ "$day" =~ ^[0-9]{8}$ && "$day" < "$oldest" ]]; then rclone purge "$there/removed/$day" </dev/null; fi
    done < <(remote_folders "$there/removed")
    date +%s > "$STATE/objects"
    ;;
  restore)
    [ -n "$from" ] || die "no objects are waiting to come back to this server"
    rclone copy --immutable "$(remote_root)/$from/objects" "$here"
    rclone check --one-way --download "$(remote_root)/$from/objects" "$here" ||
      die "an object here is not the one in the copy; run this again"
    in_pg rm -f "$OBJECTS_WAITING" </dev/null
    say objects "$(rclone lsf -R --files-only "$here" | wc -l) objects are back"
    ;;
  *) echo "usage: objects.sh send | restore" >&2; exit 2 ;;
esac
