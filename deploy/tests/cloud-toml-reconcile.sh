#!/usr/bin/env bash
# Runs bootstrap.sh's cloud.toml reconcile block against fixture files.
#
# WHY THIS EXISTS. Five consecutive deploys were blocked inside `deploy/bootstrap.sh`, and CI ran
# none of it: the file is shipped to a box over SSH and executed there, so every gate in `pr.yml`
# was green while the script could not complete. Four of the five were the same shape — the gap
# between a fresh CI checkout and a real box that has bootstrapped before — and the fifth was a
# plain shell bug in the fix for the fourth:
#
#   * a `cloud.toml` that step 2 had chowned to uid 10001, which step 7b then could not write;
#   * `internal_shared_secret` having no upgrade path, so the cloud crash-looped after ADR-0097;
#   * the reconciles reporting `set` for keys they had never written;
#   * and then `cloud_toml_mint_key_if_absent … ; case "$?"`, which under `set -e` exits before the
#     `case` is reached — so answering "already there" *killed bootstrap*, on every box that had
#     the key. Deploy #19 died on it, after the reconcile above it had just succeeded.
#
# None of those needed a VPS to catch. They needed the block to be RUN, over the file states a real
# box presents. That is all this does: extract the helper region and the reconcile block verbatim
# from bootstrap.sh, run them against a fixture `secrets/cloud.toml`, and assert both the exit
# status and what was written where.
#
# It extracts rather than duplicates deliberately — a transcribed copy is a copy that drifts, and a
# test that passes against a copy of the old code is worse than no test. If the extraction stops
# matching the file the assertions below fail loudly rather than vacuously passing.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
BOOTSTRAP="$HERE/../bootstrap.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

fails=0
fail() { printf 'FAIL  %s\n' "$1" >&2; fails=$((fails + 1)); }
pass() { printf 'ok    %s\n' "$1"; }

# --------------------------------------------------------------------------------------------------
# Extract the two regions, and refuse to run if either came out empty or incomplete.
# --------------------------------------------------------------------------------------------------
# `|| true`: a `grep` that matches nothing fails, and under `set -o pipefail` that failure
# propagates out of the substitution and kills the assignment. An empty answer is a real
# answer here — the caller checks for it and says something useful.
line_of() { grep -n "$1" "$BOOTSTRAP" | head -1 | cut -d: -f1 || true; }

h_start="$(line_of '^# 1c\.')"
h_end=$(( $(line_of '^# 1\. PostgreSQL credentials\.') - 1 ))
c_start="$(line_of '^  qr_note=')"
c_end=$(( $(awk -v s="$c_start" 'NR>s && /^fi$/ {print NR; exit}' "$BOOTSTRAP") - 1 ))

[ -n "$h_start" ] && [ -n "$c_start" ] && [ "$h_end" -gt "$h_start" ] && [ "$c_end" -gt "$c_start" ] || {
  echo "FAIL  could not locate the helper region or the reconcile block in bootstrap.sh" >&2
  echo "      the markers this test keys on have moved; re-point line_of() above" >&2
  exit 1
}

{
  echo 'set -euo pipefail'
  echo 'SECRETS="$PWD/secrets"'
  sed -n "${h_start},${h_end}p" "$BOOTSTRAP"
  sed -n "${c_start},${c_end}p" "$BOOTSTRAP"
  echo 'echo "done   bootstrap complete"'
} > "$WORK/reconcile.sh"

for fn in cloud_toml_reader cloud_toml_writer cloud_toml_state cloud_toml_append \
          cloud_toml_key_is_top_level cloud_toml_mint_key_if_absent; do
  grep -q "^$fn() {" "$WORK/reconcile.sh" || fail "extraction lost $fn()"
done
for call in 'cloud_toml_mint_key_if_absent table_token_secret' \
            'cloud_toml_mint_key_if_absent internal_shared_secret' \
            'cloud_toml_key_is_top_level internal_shared_secret'; do
  grep -q "$call" "$WORK/reconcile.sh" || fail "extraction lost the call: $call"
done
bash -n "$WORK/reconcile.sh" || fail "the extracted region does not parse"

# Step 2c, the [release_source] block, runs on the same helpers and is its own script.
r_start="$(line_of '^# 2c\.')"
r_end=$(( $(line_of '^# 2d\.') - 1 ))
[ -n "$r_start" ] && [ "$r_end" -gt "$r_start" ] || {
  echo "FAIL  could not locate step 2c ([release_source]) in bootstrap.sh" >&2
  exit 1
}
{
  echo 'set -euo pipefail'
  echo 'SECRETS="$PWD/secrets"'
  sed -n "${h_start},${h_end}p" "$BOOTSTRAP"
  sed -n "${r_start},${r_end}p" "$BOOTSTRAP"
  echo 'echo "done   bootstrap complete"'
} > "$WORK/release.sh"
grep -q '} | cloud_toml_append' "$WORK/release.sh" || fail "extraction lost step 2c's append"
bash -n "$WORK/release.sh" || fail "the extracted step 2c does not parse"

# Step 2d, the [cell] block (ADR-0179 C8), runs on the same helpers and is its own script.
d_start="$(line_of '^# 2d\.')"
d_end=$(( $(line_of '^# 3\. NATS') - 1 ))
[ -n "$d_start" ] && [ "$d_end" -gt "$d_start" ] || {
  echo "FAIL  could not locate step 2d ([cell]) in bootstrap.sh" >&2
  exit 1
}
{
  echo 'set -euo pipefail'
  echo 'SECRETS="$PWD/secrets"'
  sed -n "${h_start},${h_end}p" "$BOOTSTRAP"
  sed -n "${d_start},${d_end}p" "$BOOTSTRAP"
  echo 'echo "done   bootstrap complete"'
} > "$WORK/cell.sh"
grep -q '} | cloud_toml_append' "$WORK/cell.sh" || fail "extraction lost step 2d's append"
bash -n "$WORK/cell.sh" || fail "the extracted step 2d does not parse"
[ "$fails" = 0 ] || { echo "refusing to assert against a broken extraction" >&2; exit 1; }
pass "extracted the helpers, the reconcile block and steps 2c and 2d from bootstrap.sh"

# --------------------------------------------------------------------------------------------------
# Scenarios. Each writes a fixture cloud.toml, runs the block, and checks status + output.
# --------------------------------------------------------------------------------------------------
cd "$WORK"

scenario() {   # $1 = name; stdin = the fixture cloud.toml
  name="$1"
  rm -rf secrets && mkdir -p secrets
  cat > secrets/cloud.toml
  set +e
  out="$(bash "$WORK/reconcile.sh" 2>&1)"
  rc=$?
  set -e
}

expect_completed() {
  [ "$rc" = 0 ] || { fail "$name: exited $rc (bootstrap would have stopped here)"; printf '%s\n' "$out" | sed 's/^/      /' >&2; return; }
  case "$out" in
    *"done   bootstrap complete"*) pass "$name: completed" ;;
    *) fail "$name: never reached the end of the block"; printf '%s\n' "$out" | sed 's/^/      /' >&2 ;;
  esac
}
expect_says()     { case "$out" in *"$1"*) pass "$name: said \"$1\"" ;; *) fail "$name: did not say \"$1\""; printf '%s\n' "$out" | sed 's/^/      /' >&2 ;; esac; }
expect_silent_on(){ case "$out" in *"$1"*) fail "$name: should not have mentioned \"$1\""; printf '%s\n' "$out" | sed 's/^/      /' >&2 ;; *) pass "$name: silent on \"$1\"" ;; esac; }

# The key must land ABOVE the first table header, which is the only place the cloud reads it: step
# 7b appends `[artifacts]`, so a key appended to the end parses as `artifacts.<key>` — still at the
# start of its line, still found by a bare `grep -q`, and never read.
expect_top_level() {
  k="$(grep -n "^$1" secrets/cloud.toml | head -1 | cut -d: -f1 || true)"
  t="$(grep -n '^\[' secrets/cloud.toml | head -1 | cut -d: -f1 || true)"
  if [ -z "$k" ]; then fail "$name: $1 was not written at all"
  elif [ -n "$t" ] && [ "$k" -ge "$t" ]; then fail "$name: $1 landed at line $k, at or below the first table header at $t"
  else pass "$name: $1 is top-level (line $k, first table at ${t:-none})"
  fi
}

# --- A. Every key already there. THE REGRESSION: this is every box that has bootstrapped since the
#        template carried them, and the "already there" answer used to kill the script.
#
#        Add a key to the template and it belongs here too, or this scenario stops meaning "a fully
#        reconciled box" and starts meaning "a box missing the newest key" — which is scenario B.
scenario "A every key present" <<'EOF'
bind = "0.0.0.0:8080"
internal_shared_secret = "aaaa"
table_token_secret = "bbbb"
archive_key_secret = "cccc"
integration_secret = "dddd"

[artifacts]
bucket = "pos-artifacts"
EOF
expect_completed
expect_silent_on "set    cloud.toml"

# --- B. Deploy #19's exact path: one key to mint, one already present.
scenario "B one to mint, one present" <<'EOF'
bind = "0.0.0.0:8080"
internal_shared_secret = "aaaa"

[artifacts]
bucket = "pos-artifacts"
EOF
expect_completed
expect_says "set    cloud.toml table_token_secret"
expect_top_level table_token_secret

# --- C. A box that predates both keys — the upgrade run has to add them, in the right place.
scenario "C neither present" <<'EOF'
bind = "0.0.0.0:8080"

[artifacts]
bucket = "pos-artifacts"
EOF
expect_completed
expect_says "set    cloud.toml table_token_secret"
expect_says "set    cloud.toml internal_shared_secret"
expect_top_level table_token_secret
expect_top_level internal_shared_secret

# --- D. A person appended the fatal key by hand, which lands inside [artifacts]. bootstrap cannot
#        fix it (it never rewrites a secret it finds) but it must say so — pos_cloud will not start.
scenario "D internal_shared_secret misplaced by hand" <<'EOF'
bind = "0.0.0.0:8080"
table_token_secret = "bbbb"

[artifacts]
bucket = "pos-artifacts"
internal_shared_secret = "wrong-place"
EOF
expect_completed
expect_says "REFUSE TO START"

# --- E. No table header at all: every key counts as top-level, and the append path runs instead of
#        the sed path.
scenario "E no table header" <<'EOF'
bind = "0.0.0.0:8080"
EOF
expect_completed
expect_top_level table_token_secret
expect_top_level internal_shared_secret

# --- F. The file cannot be read: "could not tell" must be its own answer, never rendered as "set",
#        and must not stop the run. Needs a shell that is neither root nor able to sudo.
rm -rf secrets stub && mkdir -p secrets stub
printf 'bind = "0.0.0.0:8080"\n\n[artifacts]\nb = 1\n' > secrets/cloud.toml
printf '#!/bin/sh\nexit 1\n' > stub/sudo && chmod +x stub/sudo   # `command -v sudo` finds it; it always fails
name="F unreadable cloud.toml"
if [ "$(id -u)" = 0 ]; then
  chmod 600 secrets/cloud.toml && chown 10001:10001 secrets/cloud.toml
  chmod 755 "$WORK" secrets
  set +e
  out="$(setpriv --reuid=10002 --regid=10002 --clear-groups \
           env PATH="$WORK/stub:$PATH" bash "$WORK/reconcile.sh" 2>&1)"
  rc=$?
  set -e
else
  chmod 000 secrets/cloud.toml
  set +e
  out="$(env PATH="$WORK/stub:$PATH" bash "$WORK/reconcile.sh" 2>&1)"
  rc=$?
  set -e
  chmod 600 secrets/cloud.toml
fi
expect_completed
expect_says "cannot tell whether internal_shared_secret is set"
expect_silent_on "set    cloud.toml"

# --------------------------------------------------------------------------------------------------
# Step 2c. The deploy workflow hands bootstrap.sh a repository and the block is written once; after
# that it belongs to the operator, who may have added a token. A second definition of the table is
# a TOML error that pos_cloud refuses to start on, so "already there" must be read generously.
# --------------------------------------------------------------------------------------------------
release_scenario() {   # $1 = name, $2 = RELEASE_SOURCE_REPOSITORY; stdin = the fixture cloud.toml
  name="$1"
  rm -rf secrets && mkdir -p secrets
  cat > secrets/cloud.toml
  cp secrets/cloud.toml before.toml
  set +e
  out="$(RELEASE_SOURCE_REPOSITORY="$2" bash "$WORK/release.sh" 2>&1)"
  rc=$?
  set -e
}
expect_unchanged() {
  if cmp -s before.toml secrets/cloud.toml; then pass "$name: cloud.toml untouched"
  else fail "$name: cloud.toml changed"; diff before.toml secrets/cloud.toml | sed 's/^/      /' >&2
  fi
}
# What was there stays byte for byte, and the block is one table at the end with the key directly
# under its header, which is where the cloud reads release_source.repository.
expect_release_block() {   # $1 = the repository the block names
  if ! head -c "$(wc -c < before.toml)" secrets/cloud.toml | cmp -s - before.toml; then
    fail "$name: the lines already in cloud.toml changed"; return
  fi
  if [ "$(grep '^\[' secrets/cloud.toml | tail -1)" = "[release_source]" ] &&
     [ "$(tail -1 secrets/cloud.toml)" = "repository = \"$1\"" ] &&
     [ "$(grep -c '^[^#]*release_source' secrets/cloud.toml)" = 1 ]; then
    pass "$name: [release_source] names $1, once, as the last table"
  else
    fail "$name: the block is not what the cloud reads"; sed 's/^/      /' secrets/cloud.toml >&2
  fi
}

release_scenario "R1 absent" "example-org/pos-fork" <<'TOML'
bind = "0.0.0.0:8080"
internal_shared_secret = "aaaa"

[artifacts]
bucket = "pos-artifacts"
TOML
expect_completed
expect_says "set    cloud.toml [release_source] repository = example-org/pos-fork"
expect_release_block "example-org/pos-fork"

# A commented-out example is not a block.
release_scenario "R2 only a commented example" "example-org/pos-fork" <<'TOML'
bind = "0.0.0.0:8080"
# [release_source]
# repository = "your-org/your-fork"
TOML
expect_completed
expect_release_block "example-org/pos-fork"

# The operator's own block, with the token this script is never given: left exactly as it is.
release_scenario "R3 present with a token" "example-org/pos-fork" <<'TOML'
bind = "0.0.0.0:8080"

[release_source]
repository = "example-org/private-fork"
token = "not-a-real-token"

[artifacts]
bucket = "pos-artifacts"
TOML
expect_completed
expect_says "keep   release_source"
expect_unchanged

# The same table in another spelling: appending a header here would define it twice.
release_scenario "R4 present as a dotted key" "example-org/pos-fork" <<'TOML'
bind = "0.0.0.0:8080"
release_source.repository = "example-org/pos-fork"
TOML
expect_completed
expect_says "keep   release_source"
expect_unchanged

# A private repository with no variable set: the workflow passes nothing.
release_scenario "R5 nothing passed" "" <<'TOML'
bind = "0.0.0.0:8080"
TOML
expect_completed
expect_silent_on "release_source"
expect_unchanged

# The value is written inside a TOML string, so anything but owner/name is refused.
for bad in "a/b/c" 'a"b/c' $'a/b\nc' "owner/"; do
  release_scenario "R6 not owner/name ($(printf '%q' "$bad"))" "$bad" <<'TOML'
bind = "0.0.0.0:8080"
TOML
  expect_completed
  expect_says "is not owner/name"
  expect_unchanged
done

# The file cannot be read: that is a warning and never an append. Same setup as F.
rm -rf secrets && mkdir -p secrets
printf 'bind = "0.0.0.0:8080"\n' > secrets/cloud.toml
name="R7 unreadable cloud.toml"
if [ "$(id -u)" = 0 ]; then
  chmod 600 secrets/cloud.toml && chown 10001:10001 secrets/cloud.toml
  set +e
  out="$(setpriv --reuid=10002 --regid=10002 --clear-groups \
           env PATH="$WORK/stub:$PATH" RELEASE_SOURCE_REPOSITORY=example-org/pos-fork \
           bash "$WORK/release.sh" 2>&1)"
  rc=$?
  set -e
else
  chmod 000 secrets/cloud.toml
  set +e
  out="$(env PATH="$WORK/stub:$PATH" RELEASE_SOURCE_REPOSITORY=example-org/pos-fork \
           bash "$WORK/release.sh" 2>&1)"
  rc=$?
  set -e
  chmod 600 secrets/cloud.toml
fi
expect_completed
expect_says "could not read"
expect_silent_on "set    cloud.toml"
if grep -q release_source secrets/cloud.toml; then fail "$name: wrote the block anyway"; else pass "$name: wrote nothing"; fi

# Readable but not writable: the append fails inside an `&&` list, which `set -e` must not turn
# into the end of the deploy.
rm -rf secrets && mkdir -p secrets
printf 'bind = "0.0.0.0:8080"\n' > secrets/cloud.toml
name="R8 read-only cloud.toml"
if [ "$(id -u)" = 0 ]; then
  chmod 644 secrets/cloud.toml && chown 10001:10001 secrets/cloud.toml
  set +e
  out="$(setpriv --reuid=10002 --regid=10002 --clear-groups \
           env PATH="$WORK/stub:$PATH" RELEASE_SOURCE_REPOSITORY=example-org/pos-fork \
           bash "$WORK/release.sh" 2>&1)"
  rc=$?
  set -e
else
  chmod 444 secrets/cloud.toml
  set +e
  out="$(env PATH="$WORK/stub:$PATH" RELEASE_SOURCE_REPOSITORY=example-org/pos-fork \
           bash "$WORK/release.sh" 2>&1)"
  rc=$?
  set -e
  chmod 600 secrets/cloud.toml
fi
expect_completed
expect_says "could not write"
expect_silent_on "set    cloud.toml"
if grep -q release_source secrets/cloud.toml; then fail "$name: wrote the block anyway"; else pass "$name: wrote nothing"; fi

# --------------------------------------------------------------------------------------------------
# Step 2d. The deploy workflow hands bootstrap.sh a cell's values from deploy/cells/<cell>.env and
# the [cell] block is written once (ADR-0179 C8). Like 2c it belongs to the operator afterwards, it is
# never written from a value the cloud would refuse, and no value ever fails the deploy.
# --------------------------------------------------------------------------------------------------
cell_scenario() {   # $1 = name, then KEY=value pairs for the environment; stdin = the fixture
  name="$1"; shift
  rm -rf secrets && mkdir -p secrets
  cat > secrets/cloud.toml
  cp secrets/cloud.toml before.toml
  set +e
  out="$(env "$@" bash "$WORK/cell.sh" 2>&1)"
  rc=$?
  set -e
}
VN1=(CELL_ID=vn1 CELL_COUNTRY_ALIAS=vn CELL_HOME_COUNTRY=VN CELL_RUNS_IN=VN
     CELL_BASE_URL=https://vn1.example.com)

cell_scenario "D1 absent" "${VN1[@]}" <<'TOML'
bind = "0.0.0.0:8080"

[artifacts]
bucket = "pos-artifacts"
TOML
expect_completed
expect_says "set    cloud.toml [cell] cell_id = vn1"
if head -c "$(wc -c < before.toml)" secrets/cloud.toml | cmp -s - before.toml &&
   [ "$(grep '^\[' secrets/cloud.toml | tail -1)" = "[cell]" ] &&
   [ "$(tail -5 secrets/cloud.toml | tr '\n' '|')" = \
     'cell_id = "vn1"|country_alias = "vn"|home_country = "VN"|base_url = "https://vn1.example.com"|runs_in = "VN"|' ]; then
  pass "$name: [cell] is the last table, with every key the cloud reads"
else
  fail "$name: the block is not what the cloud reads"; sed 's/^/      /' secrets/cloud.toml >&2
fi

cell_scenario "D2 no alias" CELL_ID=jp1 CELL_HOME_COUNTRY=JP CELL_RUNS_IN=JP \
  CELL_BASE_URL=https://jp1.example.com <<'TOML'
bind = "0.0.0.0:8080"
TOML
expect_completed
if grep -q country_alias secrets/cloud.toml; then fail "$name: wrote an empty alias"
else pass "$name: no alias line"; fi

# The operator's own block, perhaps with the directory keys (C2): left exactly as it is.
for spelling in '[cell]' '[ cell ]' 'cell.cell_id = "vn1"' '  cell = { cell_id = "vn1" }'; do
  cell_scenario "D3 present as $spelling" "${VN1[@]}" <<TOML
bind = "0.0.0.0:8080"
$spelling
TOML
  expect_completed
  expect_says "keep   cell"
  expect_unchanged
done

# A commented-out example is not a block.
cell_scenario "D4 only a commented example" "${VN1[@]}" <<'TOML'
bind = "0.0.0.0:8080"
# [cell]
# cell_id = "vn1"
TOML
expect_completed
expect_says "set    cloud.toml [cell]"

# Nothing passed is level 0: no block, and nothing said.
cell_scenario "D5 nothing passed" <<'TOML'
bind = "0.0.0.0:8080"
TOML
expect_completed
expect_silent_on "cell"
expect_unchanged

# A value the cloud would refuse at boot is never written, and the deploy goes on.
for bad in "CELL_ID=VN" "CELL_ID=vn" "CELL_COUNTRY_ALIAS=VNM" "CELL_HOME_COUNTRY=vn" \
           "CELL_RUNS_IN=" "CELL_BASE_URL=http://vn1.example.com" \
           "CELL_BASE_URL=https://vn1.example.com/path" 'CELL_BASE_URL=https://a"b.example.com'; do
  cell_scenario "D6 refused $bad" "${VN1[@]}" "$bad" <<'TOML'
bind = "0.0.0.0:8080"
TOML
  expect_completed
  expect_says "[cell] not written"
  expect_unchanged
done

# --------------------------------------------------------------------------------------------------
# backup.sh's region note (ADR-0179 C7, recorded in C8): a warning and never a stop. Kept in this
# file because it is the deploy test pr.yml runs.
# --------------------------------------------------------------------------------------------------
BACKUP="$HERE/../backup.sh"
n_start="$(grep -n '^env_value() {' "$BACKUP" | cut -d: -f1 || true)"
n_end="$(awk -v s="$n_start" 'NR>s && /^}$/ {print NR; exit}' "$BACKUP")"
[ -n "$n_start" ] && [ -n "$n_end" ] || { echo "FAIL  could not locate the region note in backup.sh" >&2; exit 1; }
{
  echo 'set -euo pipefail'
  echo 'HERE="$PWD"'
  sed -n "${n_start},${n_end}p" "$BACKUP"
  echo 'backup_region_note'
  echo 'echo "done   bootstrap complete"'
} > "$WORK/region.sh"
bash -n "$WORK/region.sh" || fail "the extracted region note does not parse"

region_case() {   # $1 = name, $2 = .env contents ("" for none), then KEY=value overrides
  name="$1"; contents="$2"; shift 2
  rm -f .env
  if [ -n "$contents" ]; then printf '%s\n' "$contents" > .env; fi
  set +e
  out="$(env -u BACKUP_COUNTRY -u CELL_HOME_COUNTRY "$@" bash "$WORK/region.sh" 2>&1)"
  rc=$?
  set -e
}
region_case "B1 same country" $'CELL_HOME_COUNTRY=VN\nBACKUP_COUNTRY=VN'
expect_completed; expect_says "region   backups rest in VN"
region_case "B2 another country" $'CELL_HOME_COUNTRY=VN\nBACKUP_COUNTRY=SG'
expect_completed; expect_says "backups rest in SG, outside this cell's home country VN"
region_case "B3 not recorded" ""
expect_completed; expect_says "is not recorded"
region_case "B4 the environment overrides .env" "BACKUP_COUNTRY=SG" BACKUP_COUNTRY=VN CELL_HOME_COUNTRY=VN
expect_completed; expect_says "region   backups rest in VN"
rm -f .env

# --------------------------------------------------------------------------------------------------
# guest_host (ADR-0283 decision 1): derived from caddy.env's GUEST_DOMAIN, written above the first
# table header like trusted_proxy_hops, replaced when it changes, and never written for a value
# that is not a host name (it is spliced into a sed expression).
# --------------------------------------------------------------------------------------------------
g_start="$(line_of '^  # guest_host is DERIVED')"
g_end="$(awk -v s="$g_start" 'NR>s && /^  fi$/ {print NR; exit}' "$BOOTSTRAP")"
if [ -z "$g_start" ] || [ -z "$g_end" ]; then
  fail "could not locate the guest_host reconcile in bootstrap.sh"
else
  { echo 'set -euo pipefail'; echo 'SECRETS="$PWD/secrets"'; echo 'CADDY_DOMAIN=cloud.example.com'
    echo 'CADDY_GUEST_DOMAIN="$1"'; sed -n "${g_start},${g_end}p" "$BOOTSTRAP"; } > "$WORK/guest.sh"
  rm -rf secrets && mkdir -p secrets
  printf 'bind = "x"\n\n[artifacts]\nbucket = "b"\n' > secrets/cloud.toml
  bash "$WORK/guest.sh" order.example.com >/dev/null
  if [ "$(sed -n '/^guest_host/=' secrets/cloud.toml)" -lt "$(sed -n '/^\[artifacts\]/=' secrets/cloud.toml)" ] \
     && grep -q '^guest_host = "order.example.com"$' secrets/cloud.toml; then
    pass "H1 guest_host is written above the first table"
  else
    fail "H1 guest_host is written above the first table"; cat secrets/cloud.toml >&2
  fi
  bash "$WORK/guest.sh" new.example.com >/dev/null
  if [ "$(grep -c '^guest_host' secrets/cloud.toml)" = 1 ] && grep -q '^guest_host = "new.example.com"$' secrets/cloud.toml; then
    pass "H2 a changed GUEST_DOMAIN replaces guest_host"
  else
    fail "H2 a changed GUEST_DOMAIN replaces guest_host"; cat secrets/cloud.toml >&2
  fi
  out="$(bash "$WORK/guest.sh" 'bad/host;x' 2>&1)"
  if grep -q '^guest_host = "new.example.com"$' secrets/cloud.toml && printf '%s' "$out" | grep -q 'not a lower-case host name'; then
    pass "H3 a value that is not a host name is refused"
  else
    fail "H3 a value that is not a host name is refused"
  fi
  printf 'bind = "x"\n' > secrets/cloud.toml
  bash "$WORK/guest.sh" "" >/dev/null
  if grep -q guest_host secrets/cloud.toml; then fail "H4 an empty GUEST_DOMAIN writes nothing"; else pass "H4 an empty GUEST_DOMAIN writes nothing"; fi
fi

# --------------------------------------------------------------------------------------------------
# The first run of the WHOLE script, on a box with no secrets yet. The cloud.toml template is an
# unquoted heredoc (it interpolates the minted secrets), so a backtick in one of its comments is a
# command substitution: it RUNS that word on the box and pastes its output into the file. On a box
# with ImageMagick installed, the word `stream` printed its usage text into cloud.toml as bare lines,
# and pos_cloud refused to parse the file. Shims stand in for every word the comments name; each
# shim leaves a marker, and docker answers "not here" so nothing tries to start a stack.
# --------------------------------------------------------------------------------------------------
first="$WORK/first-run"
mkdir -p "$first/bin" "$first/deploy"
cp -R "$HERE/../." "$first/deploy/"
rm -rf "$first/deploy/secrets" "$first/deploy/.env"
for word in stream pos_cloud nats subject filter_subject max_messages max_bytes get_or_create_stream; do
  printf '#!/bin/sh\necho ran >> "%s/ran-%s"\necho\necho "OUTPUT OF %s"\n' "$first" "$word" "$word" > "$first/bin/$word"
  chmod +x "$first/bin/$word"
done
printf '#!/bin/sh\nexit 1\n' > "$first/bin/docker"
chmod +x "$first/bin/docker"
# The script hands cloud.toml to the app's uid 10001 with `chown`, or `sudo -n chown` for a non-root
# deploy user. A CI runner has passwordless sudo, so that hand-over succeeds and the runner can then
# no longer read the file this section checks. Ownership is not what is tested here: `chown` keeps
# the file where it is and `sudo` is not available, so the checks below read what the run wrote.
printf '#!/bin/sh\nexit 0\n' > "$first/bin/chown"
printf '#!/bin/sh\nexit 1\n' > "$first/bin/sudo"
chmod +x "$first/bin/chown" "$first/bin/sudo"
name="I1 a first run completes"
if out="$(cd "$first/deploy" && PATH="$first/bin:$PATH" POS_BOOTSTRAP_NO_UP=1 \
  DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com bash ./bootstrap.sh 2>&1)"; then
  pass "$name"
else
  fail "$name"; printf '%s\n' "$out" | tail -20 >&2
fi
[ -r "$first/deploy/secrets/cloud.toml" ] || fail "the first run left no readable cloud.toml"
name="I2 the cloud.toml template runs no command"
if ls "$first"/ran-* >/dev/null 2>&1 || grep -q 'OUTPUT OF' "$first/deploy/secrets/cloud.toml" 2>/dev/null; then
  fail "$name: $(cd "$first" && ls ran-* 2>/dev/null | tr '\n' ' ')"
else
  pass "$name"
fi
name="I3 the comments keep their words"
if grep -q '^# `stream` must be the same name' "$first/deploy/secrets/cloud.toml" 2>/dev/null; then
  pass "$name"
else
  fail "$name"; grep -n -e 'must be the same name' -e 'as plaintext' "$first/deploy/secrets/cloud.toml" 2>&1 | head -5 | sed 's/^/      /' >&2
fi
name="I4 every non-comment line of cloud.toml is TOML-shaped"
stray="$(grep -v -e '^#' -e '^[[:space:]]*$' -e '^[a-z_]* = ' -e '^\[[a-z_]*\]$' "$first/deploy/secrets/cloud.toml" 2>/dev/null || true)"
if [ -s "$first/deploy/secrets/cloud.toml" ] && [ -z "$stray" ]; then
  pass "$name"
else
  fail "$name"; printf '%s\n' "$stray" | head -5 | sed 's/^/      /' >&2
fi

# --------------------------------------------------------------------------------------------------
# The first run of a box with Docker. pos_cloud starts before Garage has minted the keys [artifacts]
# holds, so the run must start it again, once, after they are written. docker is a shim that logs.
# --------------------------------------------------------------------------------------------------
stack="$WORK/stack"
mkdir -p "$stack/bin"
cp -R "$HERE/../." "$stack/"
rm -rf "$stack/secrets" "$stack/.env"
cp "$first/bin/chown" "$first/bin/sudo" "$stack/bin/"
cat > "$stack/bin/docker" <<'SHIM'
#!/bin/sh
here="$(dirname "$0")/.."
grep -q '^\[artifacts\]' "$here/secrets/cloud.toml" 2>/dev/null && had=with || had=without
echo "$* ($had artifacts)" >> "$here/docker.log"
case "$*" in
  *"garage status") echo '0123456789abcdef  garage  172.18.0.2:3901  NO ROLE ASSIGNED' ;;
  # Says "No nodes" first and goes on: a reader that leaves at the match breaks the pipe on it.
  *"layout show") echo 'No nodes currently have a role in the cluster.'; sleep 1; echo 'Current cluster layout version: 0' || exit 141 ;;
  *"key create"*) printf 'Key ID: GKfake\nSecret key: fake\n' ;;
esac
SHIM
chmod +x "$stack/bin/docker"
stack_run() { (cd "$stack" && env PATH="$stack/bin:$PATH" DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com bash ./bootstrap.sh 2>&1); }
out="$(stack_run || true)"
restarts() { grep -c 'restart pos_cloud (with artifacts)' "$stack/docker.log" || true; }
name="A1 pos_cloud is started again once [artifacts] is written"
if grep -q 'up -d.*(without artifacts)' "$stack/docker.log" && [ "$(restarts)" = 1 ]; then pass "$name"; else
  fail "$name"; sed 's/^/      /' "$stack/docker.log" >&2
fi
name="A5 a new Garage is given its layout, however fast its answer is read"
if grep -q 'layout assign' "$stack/docker.log" && grep -q 'layout apply' "$stack/docker.log"; then pass "$name"; else fail "$name"; fi
name="A2 the run ends with where the setup token is"
if printf '%s\n' "$out" | tail -1 | grep -q '^next .*/setup .*admin_setup_token'; then pass "$name"; else fail "$name"; fi
name="A3 a second run restarts nothing and repeats no token line"
out="$(stack_run || true)"
if [ "$(restarts)" = 1 ] && ! printf '%s\n' "$out" | grep -q '^next '; then pass "$name"; else fail "$name"; fi
name="A4 Garage listens on IPv4, which every host has"
if grep -q '\[::\]' "$stack/secrets/garage.toml"; then fail "$name"; else pass "$name"; fi

# --------------------------------------------------------------------------------------------------
# The event bus's port is opt-in (ADR-0310). Whole runs on the box the first run above left behind,
# with a certificate placed so that only NATS_PUBLIC decides: closed by default, opened by
# NATS_PUBLIC=1, the choice kept by a later run with no NATS_PUBLIC (as the deploy workflow's are)
# and by one that rewrites caddy.env from DOMAIN, closed again by NATS_PUBLIC=0, and an upgraded box
# with nothing recorded keeping the posture it is observed to use.
# --------------------------------------------------------------------------------------------------
bus_run() {   # $@ = extra environment; leaves the run's output in $out and its status in $rc
  set +e
  out="$(cd "$first/deploy" && env PATH="$first/bin:$PATH" POS_BOOTSTRAP_NO_UP=1 "$@" bash ./bootstrap.sh 2>&1)"
  rc=$?
  set -e
}
bus_expect() {   # $1 = name, $2 = expected NATS_PUBLIC, $3 = expected NATS_PUBLISH
  recorded="$(sed -n 's/^NATS_PUBLIC=//p' "$first/deploy/secrets/caddy.env" | tail -1)"
  publish="$(sed -n 's/^NATS_PUBLISH=//p' "$first/deploy/.env")"
  tls=no; grep -q '^tls {' "$first/deploy/secrets/nats.conf" && tls=yes
  want_tls=no; [ "$3" = "0.0.0.0:4222" ] && want_tls=yes
  if [ "$rc" = 0 ] && [ "$recorded" = "$2" ] && [ "$publish" = "$3" ] && [ "$tls" = "$want_tls" ] &&
     [ "$(grep -c '^NATS_PUBLIC=' "$first/deploy/secrets/caddy.env")" = 1 ]; then
    pass "$1"
  else
    fail "$1: rc=$rc NATS_PUBLIC=$recorded NATS_PUBLISH=$publish tls=$tls"
    printf '%s\n' "$out" | grep -e NATS -e 'event bus' | sed 's/^/      /' >&2
  fi
}
name="N0 the first run recorded the bus closed"
bus_expect "$name" 0 127.0.0.1:4222
mkdir -p "$first/deploy/secrets/tls"
printf 'cert\n' > "$first/deploy/secrets/tls/fullchain.pem"
printf 'key\n' > "$first/deploy/secrets/tls/privkey.pem"
bus_run
bus_expect "N1 with a certificate and no NATS_PUBLIC the bus stays closed" 0 127.0.0.1:4222
case "$out" in *"not published (NATS_PUBLIC=0"*) pass "N1 it says why" ;; *) fail "N1 it says why" ;; esac
bus_run NATS_PUBLIC=1
bus_expect "N2 NATS_PUBLIC=1 publishes it with TLS" 1 0.0.0.0:4222
bus_run
bus_expect "N3 a run without NATS_PUBLIC keeps it published" 1 0.0.0.0:4222
bus_run DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com
bus_expect "N4 a run that rewrites caddy.env from DOMAIN keeps it" 1 0.0.0.0:4222
bus_run NATS_PUBLIC=yes
name="N5 a NATS_PUBLIC that is not 0 or 1 is refused"
if [ "$rc" != 0 ] && printf '%s' "$out" | grep -q "must be 1"; then pass "$name"; else fail "$name"; fi
# An upgraded box: the bus is published, nothing is recorded, and cloud.toml arms no cursor.
sed -i '/^NATS_PUBLIC=/d' "$first/deploy/secrets/caddy.env"
bus_run
bus_expect "N6 an upgraded box whose cloud does not read the bus closes it" 0 127.0.0.1:4222
# The same box with the cursor armed, published again first so that it is observed published.
bus_run NATS_PUBLIC=1
sed -i '/^NATS_PUBLIC=/d' "$first/deploy/secrets/caddy.env"
printf '\n[nats]\nurl = "tls://:t@203-0-113-9.sslip.io:4222"\n' >> "$first/deploy/secrets/cloud.toml"
bus_run
bus_expect "N7 an upgraded box whose cloud reads the bus keeps it published" 1 0.0.0.0:4222
bus_run NATS_PUBLIC=0
bus_expect "N8 NATS_PUBLIC=0 closes it again" 0 127.0.0.1:4222
case "$out" in *"its tls:// url cannot connect"*) pass "N8 it warns that the cursor url no longer fits" ;; *) fail "N8 it warns that the cursor url no longer fits" ;; esac

# --------------------------------------------------------------------------------------------------
# The cell's size (sizes/<CELL_SIZE>.env): copied into .env, kept by a run that names none, and refused when
# there is no such size. compose.yml's own defaults are the small size, so a tree with no .env is one.
# --------------------------------------------------------------------------------------------------
size_expect() {   # $1 = name, $2 = the size .env must record and carry whole
  want="$( { echo "CELL_SIZE=$2"; grep '^[A-Z_]*=' "$HERE/../sizes/$2.env"; } | sort)"
  got="$(grep -E '^(CELL_SIZE|POSTGRES_|POS_CLOUD_(MEMORY|CPUS))' "$first/deploy/.env" | sort)"
  if [ "$rc" = 0 ] && [ "$got" = "$want" ]; then pass "$1"; else fail "$1"; printf '%s\n' "$got" >&2; fi
}
bus_run
size_expect "Z1 a cell that names no size is small" small
bus_run CELL_SIZE=b
size_expect "Z2 CELL_SIZE=b takes that size" b
bus_run
size_expect "Z3 a run without CELL_SIZE keeps the size" b
bus_run CELL_SIZE=../a
name="Z4 a size there is no file for is refused, and .env stays"
if [ "$rc" != 0 ] && grep -q '^CELL_SIZE=b$' "$first/deploy/.env"; then pass "$name"; else fail "$name"; fi
name="Z5 compose.yml's defaults are the small size"
drift=""
while IFS='=' read -r key value; do
  grep -q "\${$key:-$value}" "$HERE/../compose.yml" || drift="$drift $key=$value"
done < <(grep '^[A-Z_]*=' "$HERE/../sizes/small.env")
if [ -z "$drift" ]; then pass "$name"; else fail "$name:$drift"; fi

# --------------------------------------------------------------------------------------------------
# recovery/restore.sh takes the old server's [artifacts] out of cloud.toml. Every other table stays,
# also one whose name begins with the same letter and stands right behind it.
# --------------------------------------------------------------------------------------------------
eval "$(grep -E '^ARTIFACTS_(PRINT|DROP)=' "$HERE/../recovery/lib.sh")"
recovered="$WORK/recovered.toml"
printf 'bind = "x"\n\n[artifacts]\nbucket = "old"\n\n[alert_email]\nto = "ops"\n\n[cell]\nid = "vn1"\n' > "$recovered"
name="A1 the [artifacts] table alone is read"
if [ "$(sed -n "$ARTIFACTS_PRINT" "$recovered" | grep -c ' = ')" = 1 ]; then pass "$name"; else fail "$name"; fi
name="A2 taking [artifacts] out keeps every other table"
sed -i "$ARTIFACTS_DROP" "$recovered"
if [ "$(grep -v '^$' "$recovered")" = "$(printf 'bind = "x"\n[alert_email]\nto = "ops"\n[cell]\nid = "vn1"')" ]; then pass "$name"; else fail "$name"; fi

# --------------------------------------------------------------------------------------------------
# The static rule the fifth blocker earned: read a helper's status through a captured variable, not
# through `$?`. `cmd || rc=$?` is exempt from `set -e` and captures in one step; a bare `cmd`
# followed by `case "$?"` exits the script before the `case` runs. The comment on line 111 of
# bootstrap.sh is allowed to mention `$?`; code is not.
# --------------------------------------------------------------------------------------------------
name="G no bare \$? reads"
offenders="$(grep -n '\$?' "$HERE"/../*.sh | grep -v '^\([^:]*\):\([0-9]*\):[[:space:]]*#' | grep -v '|| [a-z_]*_rc=\$?' || true)"
if [ -n "$offenders" ]; then
  fail "$name: read a status through \$? instead of \`|| rc=\$?\`"
  printf '%s\n' "$offenders" | sed 's/^/      /' >&2
else
  pass "$name"
fi

printf '\n'
if [ "$fails" = 0 ]; then echo "deploy/tests/cloud-toml-reconcile.sh: all checks passed"; else echo "$fails check(s) failed" >&2; exit 1; fi
