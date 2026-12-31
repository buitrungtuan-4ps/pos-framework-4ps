#!/usr/bin/env bash
# deploy/server.sh — a cell of two servers (ADR-0389). The second holds every write before it is
# answered, serves visitors beside the first, and takes over when a person says so.
#
#   server.sh share [PRIVATE_ADDRESS]          on the first server, once: prints the line for the second
#   server.sh join ADDRESS --bundle FILE       on a new server: does everything else
#   server.sh status                           what each server is, on any of them
#   server.sh take-over [--old-server-is-off]  on the standby: it becomes the master
#   server.sh alone                            on the master, while the standby is lost: go on without it
#   server.sh rejoin                           on a server that was master or was lost: be the standby again
#   server.sh leave                            on the standby: go for good
#   server.sh watch                            from cron: adopts a standby that is ready, and stops a server
#                                              that another one has taken over from
#
# The servers speak over the provider's private network without encryption. Whoever runs this states that
# the network is trusted: PRIVATE_NETWORK_TRUSTED=1. Two sites need a tunnel, which this does not make.
set -Eeuo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
# A server that joins has no secrets yet: they are in the bundle.
if [ "${1:-}" = join ]; then JOINING=1; (umask 077 && mkdir -p "$HERE/secrets"); fi
. "$HERE/recovery/lib.sh"

trap 'echo "FAILED   $0 stopped at line $LINENO" >&2' ERR
SERVER_ENV="$DEPLOY/secrets/server.env"
recorded() { sed -n "s/^$1=//p" "$SERVER_ENV" 2>/dev/null | tail -1 || true; }
record() {
  touch "$SERVER_ENV"
  sed -i "/^$1=/d" "$SERVER_ENV"
  printf '%s=%s\n' "$1" "$2" >> "$SERVER_ENV"
}
ADDRESS="$(recorded PRIVATE_ADDRESS)"
PEER="$(recorded PEER_ADDRESS)"

# The name a standby gives itself, which the master waits for by.
name_of() { echo "server_${1//./_}"; }
# Runs SQL on the server at address $1, from inside this server's PostgreSQL image.
sql_at() {
  PGPASSWORD="$POSTGRES_PASSWORD" PGCONNECT_TIMEOUT=2 compose run --rm --no-deps -T -e PGPASSWORD -e PGCONNECT_TIMEOUT \
    --entrypoint psql postgres -X -v ON_ERROR_STOP=1 -h "$1" -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Atc "$2" </dev/null 2>/dev/null
}
# The same from the running container, which is quicker; the watch asks every five seconds.
ask() {
  compose exec -T -e PGPASSWORD="$POSTGRES_PASSWORD" -e PGCONNECT_TIMEOUT=2 postgres \
    psql -X -h "$1" -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Atc "$2" </dev/null 2>/dev/null
}
# master:<timeline>, or standby:<timeline it follows>. The timeline grows with each take-over.
ROLE="SELECT CASE WHEN pg_is_in_recovery() THEN 'standby:' || coalesce((SELECT received_tli FROM pg_stat_wal_receiver), 0)
  ELSE 'master:' || ('x' || substr(pg_walfile_name(pg_current_wal_lsn()), 1, 8))::bit(32)::int END"

# bootstrap.sh writes .env anew from what it is told, so it is told again what this server runs.
settle() {
  local name value
  for name in POS_CLOUD_IMAGE CADDY_IMAGE CELL_HOME_COUNTRY BACKUP_COUNTRY; do
    value="$(sed -n "s/^$name=//p" "$DEPLOY/.env" 2>/dev/null | tail -1 || true)"
    if [ -z "${!name:-}" ] && [ -n "$value" ]; then export "$name=$value"; fi
  done
  if [ -n "${POS_CLOUD_IMAGE:-}" ]; then export POS_BOOTSTRAP_NO_BUILD=1; fi
  "$DEPLOY/bootstrap.sh" > "$STATE/bootstrap.log" 2>&1 || { tail -5 "$STATE/bootstrap.log" >&2; die "bootstrap.sh failed; all it said is in $STATE/bootstrap.log"; }
}

# cloud.toml belongs to the cloud's own user.
edit_toml() { if [ -w "$DEPLOY/secrets/cloud.toml" ]; then sed -i "$@" "$DEPLOY/secrets/cloud.toml"; else sudo -n sed -i "$@" "$DEPLOY/secrets/cloud.toml"; fi; }
# Every node names both servers and takes the one that accepts writes, so a take-over changes no setting.
name_both() {
  edit_toml "/^database_url = /{s/host=[^ \"]*/host=postgres,$1/; / target_session_attrs=/!s/\"\$/ target_session_attrs=read-write\"/}"
}

trusted() {
  [ "${PRIVATE_NETWORK_TRUSTED:-$(recorded PRIVATE_NETWORK_TRUSTED)}" = 1 ] || die "the servers speak to each other \
without encryption, so whoever can read this private network can read the cell's data. If you trust it, run this \
again with PRIVATE_NETWORK_TRUSTED=1. Two sites need a tunnel between them, which is not built (ADR-0389)"
}
private() {
  [[ "$1" =~ ^(10\.[0-9]+|172\.(1[6-9]|2[0-9]|3[01])|192\.168|100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7]))\.[0-9]+\.[0-9]+$ ]] ||
    die "'$1' is not a private address"
}
here() { ip -o -4 addr show | awk '{ sub("/.*", "", $4); print $4 }' | grep -xF -- "$1" >/dev/null || die "this server does not have the address $1"; }

wait_for() { # SECONDS COMMAND...
  local until=$((SECONDS + $1)); shift
  until "$@"; do [ "$SECONDS" -lt "$until" ] || return 1; sleep 1; done
}
answers() { [ "$(sql 'SELECT 1' 2>/dev/null || true)" = 1 ]; }

# --- the object store: one copy on one server, a copy on each of two -------------------------------
garage() { compose exec -T garage /garage "$@" </dev/null 2>/dev/null; }
garage_answers() { garage status >/dev/null; }
# How many copies there are is a setting of the whole store, so changing it takes a new layout. The
# objects and the keys stay; only which server holds what is decided again.
garage_copies() {
  local toml="$DEPLOY/secrets/garage.toml"
  if [ "${2:-}" != afresh ] && grep -q "^replication_factor = $1\$" "$toml" && garage_answers; then return; fi
  compose --progress quiet stop garage
  sed -i "s/^replication_factor = .*/replication_factor = $1/; /^rpc_public_addr/d" "$toml"
  sed -i "/^rpc_bind_addr/a rpc_public_addr = \"$ADDRESS:3901\"" "$toml"
  local volume
  volume="$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/var/lib/garage/meta"}}{{.Name}}{{end}}{{end}}' "$(compose ps -a -q garage)")"
  compose --progress quiet run --rm --no-deps -T -v "$volume:/garage-meta" --entrypoint rm postgres -f /garage-meta/cluster_layout </dev/null
  compose --progress quiet up -d --no-deps garage
  wait_for 60 garage_answers || die "the object store did not start again"
}
garage_node() { garage node id -q; }
garage_layout() { # NODE ZONE [NODE ZONE]
  local version args=("$@")
  version="$(garage layout show | sed -n 's/^Current cluster layout version: *//p')"
  while [ $# -gt 0 ]; do garage layout assign -z "$2" -c "${GARAGE_CAPACITY:-100G}" "${1%@*}" >/dev/null; shift 2; done
  garage layout apply --version $((${version:-0} + 1)) >/dev/null || true
  # What counts is that each has its place: asked again after a stop half way, nothing is left to apply.
  local shown; shown="$(garage layout show | sed '/STAGED/,$d')"
  set -- "${args[@]}"
  while [ $# -gt 0 ]; do
    [[ "$shown" == *"${1:0:16}"*"$2"* ]] || die "the object store did not take the layout with $2"
    shift 2
  done
}

# --- PostgreSQL ------------------------------------------------------------------------------------
# What both servers need: the other may follow, a lost one is noticed in seconds, and one that stays away
# cannot fill the disk. wal_log_hints, and a gigabyte of kept log, are what let an old master be turned into a
# standby without copying the whole database.
allow_following() {
  in_pg sh -c "grep -q '^host replication all all' $PGDATA_DIR/pg_hba.conf || echo 'host replication all all scram-sha-256' >> $PGDATA_DIR/pg_hba.conf" </dev/null
  local setting
  for setting in "wal_log_hints = on" "wal_keep_size = '1GB'" "wal_sender_timeout = '5s'" "wal_receiver_timeout = '5s'" "max_slot_wal_keep_size = '${SLOT_WAL_KEEP:-10GB}'"; do
    sql "ALTER SYSTEM SET $setting" >/dev/null
  done
  sql "CREATE SCHEMA IF NOT EXISTS servers;
    CREATE TABLE IF NOT EXISTS servers.standby (address text PRIMARY KEY, garage_node text NOT NULL, since timestamptz NOT NULL DEFAULT now())" >/dev/null
}
confirm_by() { sql "ALTER SYSTEM SET synchronous_standby_names = '$1'" >/dev/null; sql "SELECT pg_reload_conf()" >/dev/null; }
following() { # OF NAME: where a standby finds its master
  echo "host=$1 port=5432 user=$POSTGRES_USER password=$POSTGRES_PASSWORD application_name=$2"
}

watch_by_cron() {
  local cron; cron="$(mktemp)"
  {
    echo "# Written by deploy/server.sh (ADR-0389). It runs for a minute and is started each minute."
    echo "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
    echo "* * * * * $(id -un) $DEPLOY/server.sh watch 2>&1 | logger -t pos-server"
  } > "$cron"
  chmod 644 "$cron"
  local target="${CRON_DIR:-/etc/cron.d}/pos-cloud-server"
  cp "$cron" "$target" 2>/dev/null || sudo -n cp "$cron" "$target"
  rm -f "$cron"
}

share() {
  trusted
  ADDRESS="${1:-$ADDRESS}"
  [ -n "$ADDRESS" ] || die "name this server's private address: server.sh share 10.0.0.1"
  private "$ADDRESS"; here "$ADDRESS"
  answers || die "PostgreSQL is not running here"
  [ "$(sql 'SELECT pg_is_in_recovery()')" = f ] || die "this server is a standby; share from the master"
  allow_following
  record PRIVATE_NETWORK_TRUSTED 1
  record PRIVATE_ADDRESS "$ADDRESS"
  export PRIVATE_ADDRESS="$ADDRESS"
  POS_BOOTSTRAP_NO_UP=1 settle
  # Restarted once: for a few seconds the console waits, and stores do not notice.
  compose --progress quiet up -d --no-deps postgres garage
  wait_for 120 answers || die "PostgreSQL did not start again"
  watch_by_cron
  cat <<NEXT
shared   PostgreSQL and the object store answer on $ADDRESS

Make a new key bundle now, with secrets/garage.toml in it (deploy/README.md, "the key bundle"), and bring it to the
new server with a copy of deploy/. There, one line does the rest:

  PRIVATE_NETWORK_TRUSTED=1 ./server.sh join $ADDRESS --bundle <the bundle>

Nothing in that line is secret; the bundle is.
NEXT
}

# Puts the cell's secrets in place. Never over one that is there.
open_secrets() {
  local from="$1"
  for file in pos.env cloud.toml caddy.env garage.toml; do
    [ -s "$from/$file" ] || die "the bundle holds no $file"
  done
  for file in "$from"/*; do
    [ -e "$DEPLOY/secrets/$(basename "$file")" ] || cp -R "$file" "$DEPLOY/secrets/"
  done
}

copy_from() { # MASTER: its database, as a standby of it
  local name; name="$(name_of "$ADDRESS")"
  say copy "the database of $1"
  sql_at "$1" "SELECT pg_drop_replication_slot(slot_name) FROM pg_replication_slots WHERE slot_name = '$name' AND NOT active" >/dev/null
  compose --progress quiet run --rm --no-deps -T --entrypoint bash postgres -c "chown postgres:postgres $PGDATA_DIR && chmod 0700 $PGDATA_DIR &&
    exec gosu postgres pg_basebackup -D $PGDATA_DIR -d \"$(following "$1" "$name")\" -R -X stream -c fast -C -S $name" </dev/null
  # What the master asked for is the master's: a standby that takes over waits for nobody.
  in_pg sed -i '/^synchronous_standby_names/d' "$PGDATA_DIR/postgresql.auto.conf" </dev/null
}
receiving() { [ -n "$(sql "SELECT 1 FROM pg_stat_wal_receiver WHERE status = 'streaming'" 2>/dev/null || true)" ]; }

# From here the master's watch does its part: it sees the line, waits until this server has caught up, and
# then answers no write before this server has it.
offer() { # MASTER
  # Afresh, because the master makes the layout anew and an old one here would contradict it.
  garage_copies 2 afresh
  sql_at "$1" "INSERT INTO servers.standby (address, garage_node) VALUES ('$ADDRESS', '$(garage_node)')
    ON CONFLICT (address) DO UPDATE SET garage_node = EXCLUDED.garage_node, since = now()" >/dev/null
  say wait "for the master to adopt this server"
  # shellcheck disable=SC2329  # called through wait_for
  adopted() { [ "$(sql_at "$1" "SELECT 1 FROM pg_stat_replication WHERE application_name = '$(name_of "$ADDRESS")' AND sync_state = 'sync'")" = 1 ]; }
  wait_for "${JOIN_WAIT:-3600}" adopted "$1" || die "the master did not adopt this server. Does its cron run? See 'server.sh watch' there"
}
# shellcheck disable=SC2329  # called through wait_for
serves() {
  [ "$(docker inspect -f '{{.State.Running}}' "$(compose ps -q pos_cloud)" 2>/dev/null)" = true ] &&
    compose exec -T postgres bash -c 'exec 3<>/dev/tcp/pos_cloud/8080; printf "GET /ready HTTP/1.0\r\n\r\n" >&3; head -1 <&3 | grep " 200 "' </dev/null >/dev/null 2>&1
}

join() {
  local master="${1:-}" bundle="" opened=""
  [ -n "$master" ] || die "name the first server's private address: server.sh join 10.0.0.1 --bundle <file>"
  shift
  while [ $# -gt 0 ]; do
    case "$1" in
      --bundle) bundle="${2:?--bundle needs a file}"; shift 2 ;;
      --address) ADDRESS="${2:?--address needs an address}"; shift 2 ;;
      *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
  done
  trusted
  private "$master"
  # The address this server reaches the first one from.
  if [ -z "$ADDRESS" ]; then ADDRESS="$(ip -4 route get "$master" | sed -n 's/.* src \([0-9.]*\).*/\1/p')"; fi
  private "$ADDRESS"; here "$ADDRESS"
  [ "$ADDRESS" != "$master" ] || die "$master is this server"
  [ -n "$bundle" ] || die "say where the key bundle is: --bundle <file>"
  if [ ! -s "$DEPLOY/secrets/pos.env" ]; then
    local image="${POS_CLOUD_IMAGE:-pos-cloud:local}"
    if ! docker image inspect "$image" >/dev/null 2>&1; then
      say build "the cloud's image, which also opens the bundle"
      docker build -q -f "$DEPLOY/Dockerfile" -t "$image" "$DEPLOY/.." >/dev/null
    fi
    opened="$(mktemp -d "$DEPLOY/secrets/opened.XXXXXX")"
    cp "$bundle" "$opened/bundle.pkb"
    local passphrase=""
    read -rsp "The bundle's recovery passphrase: " passphrase; echo
    docker run --rm -i --user 0 -v "$opened:/work" -w /work --entrypoint pos-cloud "$image" \
      keys bundle-open bundle.pkb --to files <<<"$passphrase"
    open_secrets "$opened/files"
    rm -rf "$opened"
  fi
  . "$DEPLOY/secrets/pos.env"
  # With two addresses behind the name, the authority's check reaches the other server half of the time.
  [ "$(sed -n 's/^TLS_MODE=//p' "$DEPLOY/secrets/caddy.env")" != acme-http01 ] ||
    die "TLS_MODE=acme-http01 cannot renew a certificate for a name with two addresses. Move the cell to acme-dns01 or byo-cert first"
  record PRIVATE_NETWORK_TRUSTED 1
  record PRIVATE_ADDRESS "$ADDRESS"
  record PEER_ADDRESS "$master"
  export PRIVATE_ADDRESS="$ADDRESS"
  name_both "$master"
  POS_BOOTSTRAP_NO_UP=1 settle
  [ -n "$(sql_at "$master" 'SELECT 1')" ] || die "the PostgreSQL of $master does not answer with these secrets. Has 'server.sh share' run there?"
  [ -z "$(in_pg ls -A "$PGDATA_DIR" </dev/null)" ] || die "there is a database here already; nothing was touched"
  copy_from "$master"
  compose --progress quiet up -d --no-deps postgres garage
  wait_for 600 receiving || die "this server does not receive from $master"
  offer "$master"
  settle
  watch_by_cron
  wait_for 180 serves || die "the cloud does not serve here yet: docker compose logs pos_cloud"
  say joined "this server confirms every write of $master and serves. Now add its public address to the cell's name in DNS"
}

# --- the watch ---------------------------------------------------------------------------------------
adopt() { # as the master, once the standby has caught up
  local row address node names
  names="$(sql "SHOW synchronous_standby_names")"
  row="$(sql 'SELECT address, garage_node FROM servers.standby ORDER BY since DESC LIMIT 1')"
  if [ -z "$row" ]; then
    # The standby left, or was let go: this server goes on as one.
    if [ -n "$names" ]; then alone; fi
    return
  fi
  address="${row%%|*}" node="${row#*|}"
  [ "$names" != "$(name_of "$address")" ] || return 0
  [ "$(sql "SELECT 1 FROM pg_stat_replication WHERE application_name = '$(name_of "$address")' AND state = 'streaming'
    AND pg_wal_lsn_diff(pg_current_wal_lsn(), flush_lsn) < 1048576")" = 1 ] || return 0
  say adopt "$address has caught up"
  record PEER_ADDRESS "$address"
  PEER="$address"
  garage_copies 2 afresh
  garage node connect "$node" >/dev/null || true
  garage_layout "$(garage_node)" "$(name_of "$ADDRESS")" "$node" "$(name_of "$address")"
  garage repair --yes tables >/dev/null || true
  garage repair --yes blocks >/dev/null || true
  if ! { cat "$DEPLOY/secrets/cloud.toml" 2>/dev/null || sudo -n cat "$DEPLOY/secrets/cloud.toml"; } | grep "^database_url = .*host=postgres,$address " >/dev/null; then
    name_both "$address"
    compose --progress quiet restart pos_cloud >/dev/null 2>&1 || true
  fi
  confirm_by "$(name_of "$address")"
  say adopt "every write now waits for $address"
}

watch_once() {
  answers || return 0
  local mine theirs
  mine="$(sql "$ROLE")"
  if [ -n "$PEER" ]; then
    theirs="$(ask "$PEER" "$ROLE" || true)"
    if [[ "$mine" == master:* && "$theirs" == master:* && "${theirs#*:}" -gt "${mine#*:}" ]]; then
      compose --progress quiet stop pos_cloud postgres
      echo "$PEER took over (timeline ${theirs#*:}, this server was on ${mine#*:})" > "$STATE/fenced"
      die "$PEER has taken over from this server, which is stopped. Run 'server.sh rejoin' to make it the standby"
    fi
  fi
  if [[ "$mine" == master:* ]]; then adopt; fi
}
watch() {
  exec 5>"$STATE/watch.lock"
  flock -n 5 || exit 0
  local until=$((SECONDS + ${WATCH_FOR:-58}))
  while [ "$SECONDS" -lt "$until" ]; do watch_once; sleep 5; done
}

# --- what a person decides ---------------------------------------------------------------------------
alone() {
  [ "$(sql 'SELECT pg_is_in_recovery()')" = f ] || die "this server is the standby. If the master is lost, run take-over"
  confirm_by ""
  sql "DELETE FROM servers.standby" >/dev/null
  sql "SELECT pg_drop_replication_slot(slot_name) FROM pg_replication_slots WHERE NOT active" >/dev/null
  garage_copies 1
  garage_layout "$(garage_node)" pos
  say alone "this server goes on by itself. A write rests on one disk until a standby joins again"
}

take_over() {
  local off=0 went_alone=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --old-server-is-off) off=1 ;;
      --old-server-ran-alone) went_alone=1 ;;
      *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
  done
  answers || die "PostgreSQL is not running here"
  [ "$(sql 'SELECT pg_is_in_recovery()')" = t ] || die "this server is the master already"
  if [[ "$(ask "$PEER" "$ROLE" || true)" == master:* ]]; then
    say stop "$PEER still answers: it takes no more writes, and this server receives what it has"
    ask "$PEER" "ALTER SYSTEM SET default_transaction_read_only = on" >/dev/null
    ask "$PEER" "SELECT pg_reload_conf()" >/dev/null
    ask "$PEER" "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE backend_type = 'client backend' AND pid <> pg_backend_pid()" >/dev/null
    local last; last="$(ask "$PEER" 'SELECT pg_current_wal_flush_lsn()')"
    # shellcheck disable=SC2329  # called through wait_for
    received() { [ "$(sql "SELECT pg_last_wal_replay_lsn() >= '$1'")" = t ]; }
    wait_for 60 received "$last" || die "this server did not receive the last writes of $PEER; nothing was promoted"
  elif [ "$off" = 0 ]; then
    die "$PEER does not answer. That does not say that it is dead: the line between the two may be cut.
Switch it off in the provider's console first. If anybody ran 'server.sh alone' on it since the two were in step, what it
took after that is not here: add --old-server-ran-alone, and e-invoices are held until you have compared the numbers.
Then run:  server.sh take-over --old-server-is-off"
  fi
  sql "ALTER SYSTEM RESET default_transaction_read_only" >/dev/null
  sql "ALTER SYSTEM RESET synchronous_standby_names" >/dev/null
  sql "SELECT pg_reload_conf()" >/dev/null
  [ "$(sql 'SELECT pg_promote(true, 60)')" = t ] || die "PostgreSQL did not take over"
  if [ "$went_alone" = 1 ]; then
    sql "INSERT INTO einvoice_hold (reason) VALUES ('taken over from a server that had gone on alone') ON CONFLICT DO NOTHING" >/dev/null
  fi
  say master "this server takes writes from now on"
  alone
  # Its copies go to a place of its own; the old server's stop there.
  if [ -z "$(remote_problem)" ]; then "$DEPLOY/recovery/install.sh"
  else say warn "nothing is copied to a second place from here: $(remote_problem)"; fi
}

rejoin() {
  [ -n "$PEER" ] || die "this server never had another; use join"
  [[ "$(sql_at "$PEER" "$ROLE" || true)" == master:* ]] || die "$PEER is not a master that answers"
  compose --progress quiet stop pos_cloud postgres
  sql_at "$PEER" "SELECT pg_drop_replication_slot(slot_name) FROM pg_replication_slots WHERE slot_name = '$(name_of "$ADDRESS")' AND NOT active" >/dev/null
  sql_at "$PEER" "SELECT pg_create_physical_replication_slot('$(name_of "$ADDRESS")', true)" >/dev/null
  # What this server alone holds was answered to nobody, and goes. pg_rewind copies only what differs.
  local name rewound=0; name="$(name_of "$ADDRESS")"
  if in_pg gosu postgres pg_rewind -R -D "$PGDATA_DIR" --source-server="$(following "$PEER" "$name") dbname=postgres" </dev/null; then
    in_pg sh -c "echo \"primary_slot_name = '$name'\" >> $PGDATA_DIR/postgresql.auto.conf
      sed -i '/^synchronous_standby_names/d' $PGDATA_DIR/postgresql.auto.conf" </dev/null
    in_pg rm -f "$PLACE_FILE" </dev/null
    compose --progress quiet up -d --no-deps postgres garage
    if wait_for "${REWIND_WAIT:-120}" receiving; then rewound=1; else compose --progress quiet stop postgres; fi
  fi
  if [ "$rewound" = 0 ]; then
    say copy "$PEER no longer has the log this server would need; the whole database is copied again"
    in_pg find "$PGDATA_DIR" -mindepth 1 -delete </dev/null
    in_pg rm -f "$PLACE_FILE" </dev/null
    copy_from "$PEER"
    compose --progress quiet up -d --no-deps postgres garage
    wait_for 600 receiving || die "this server does not receive from $PEER"
  fi
  rm -f "$STATE/fenced"
  offer "$PEER"
  compose --progress quiet up -d --no-deps pos_cloud
  wait_for 180 serves || die "the cloud does not serve here yet: docker compose logs pos_cloud"
  say joined "this server confirms every write of $PEER again, and serves"
}

leave() {
  [ "$(sql 'SELECT pg_is_in_recovery()')" = t ] || die "this server is the master: run take-over on the other one first"
  ask "$PEER" "DELETE FROM servers.standby WHERE address = '$ADDRESS'" >/dev/null || die "$PEER does not answer; run 'server.sh alone' there"
  say wait "for $PEER to go on by itself"
  # shellcheck disable=SC2329  # called through wait_for
  let_go() { [ -z "$(ask "$PEER" "SHOW synchronous_standby_names" || echo unknown)" ]; }
  wait_for 120 let_go || die "$PEER still waits for this server; does its cron run?"
  compose --progress quiet stop
  local target="${CRON_DIR:-/etc/cron.d}/pos-cloud-server"
  rm -f "$target" 2>/dev/null || sudo -n rm -f "$target"
  say left "take this server's address out of DNS. Its copy of the data is still on its disk: delete the server"
}

status() {
  [ -n "$ADDRESS" ] || { say alone "one server; 'server.sh share' lets another join"; return; }
  if [ -e "$STATE/fenced" ]; then say stopped "$(cat "$STATE/fenced")"; return; fi
  say here "$ADDRESS $(sql "$ROLE" 2>/dev/null || echo 'does not answer')"
  [ -z "$PEER" ] || say there "$PEER $(ask "$PEER" "$ROLE" || echo 'does not answer')"
  if [ "$(sql 'SELECT pg_is_in_recovery()')" = f ]; then
    say confirms "$(sql "SELECT coalesce(string_agg(application_name || ' ' || sync_state, ', '), 'nobody') FROM pg_stat_replication")"
  fi
}

verb="${1:-}"
[ $# -eq 0 ] || shift
case "$verb" in
  share | join | status | alone | rejoin | leave | watch) "$verb" "$@" ;;
  take-over) take_over "$@" ;;
  *) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
