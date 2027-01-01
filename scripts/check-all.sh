#!/bin/bash
# Full local gate (dev container): lint, unit tests, integration tests, e2e, audit.
#   On the host the same command starts the containers first (scripts/dev.sh). Full outputs: ci-logs/check-all/.
cd "$(dirname "$0")/.."
. scripts/in-dev.sh
. scripts/env.sh
. scripts/npm.sh
git_before=$(git_state)
logs=ci-logs/check-all; mkdir -p "$logs"
rc=0
noise='^ *Compiling\|^ *Checking\|^ *Downloaded\|^ *Downloading'
# time of every step (printed at the end): where the minutes go
T_ALL=$SECONDS; T_STEP=$SECONDS; STEP=""; TIMES=""
lap() { [ -n "$STEP" ] && TIMES="$TIMES$(printf '  %-34s %4ds' "$STEP" $((SECONDS - T_STEP)))\n"; STEP="$1"; T_STEP=$SECONDS; echo "== $1"; }

lap "lint"
bash scripts/clippy.sh >"$logs/lint.log" 2>&1 && tail -3 "$logs/lint.log" || { tail -60 "$logs/lint.log"; rc=1; }

lap "no HTML5 drag (it does not work in the window on Windows while file drop is on: use ui/src/reorder.ts)"
if grep -rnE "dragstart|draggable: ?'true'" ui/src --include=*.ts; then rc=1; fi

lap "i18n catalogs"
node scripts/check-i18n.mjs | tail -3 ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1

# Every cargo test goes through counted-test.mjs: the tests found and the tests reported must agree, and what does not
# run must be named in scripts/test-skips.txt.
shown='^test result|FAILED|panicked|^count'
counted() { # log-file name, then the arguments of counted-test.mjs
  local log="$logs/$1.log"
  shift
  node scripts/counted-test.mjs --log "$log" "$@" >/dev/null 2>&1 || rc=1
  grep -E "$shown" "$log" || { echo "ERROR: no result, see $log"; rc=1; }
}

lap "the test counter itself"
node scripts/counted-test.mjs --self-test || rc=1

lap "unit tests"
counted unit --locked -p d256shell-core --lib

lap "integration tests (docker sshd, single thread: they count sshd log lines)"
counted integration --locked -p d256shell-core --test '*' -- --test-threads=1

lap "terminal tests (real ssh in a PTY; this package's binary is the askpass helper)"
counted terminal --locked -p d256shell-devbridge --test terminal -- --test-threads=1

lap "old OpenSSH clients (8.2, 7.9)"
for n in ubuntu2004 buster; do
  oldssh="$HOME/.cache/oldssh/$n/bin/ssh"
  if [ ! -x "$oldssh" ]; then echo "ERROR: $oldssh is missing: run  bash scripts/oldssh.sh $n  on the host"; rc=1; continue; fi
  echo "$n ($("$oldssh" -V 2>&1 | cut -d, -f1)):"
  D256_OLD_SSH="$oldssh" counted "$n" --locked -p d256shell-devbridge --test old_clients -- --test-threads=1
  # jump hosts (generated ssh_config) with this old client
  echo "$n jumps:"
  D256_OLD_SSH="$oldssh" counted "$n-jumps" --locked -p d256shell-devbridge --test jumps -- --test-threads=1
done
# jump hosts with the ssh of the dev container (OpenSSH 9.x)
echo "OpenSSH 9.x jumps:"
counted jumps --locked -p d256shell-devbridge --test jumps -- --test-threads=1

lap "e2e"
eout=$(bash scripts/test-e2e.sh 2>&1) || rc=1
echo "$eout" >"$logs/e2e.log"
echo "$eout" | grep -E "passed|failed|flaky|did not run|interrupted|✘|Error|^count|^e2e count"
# the line of e2e/count-reporter.ts: without it the run did not reach its end
echo "$eout" | grep -qE "^e2e count: found [0-9]+, passed [0-9]+, listed skips [0-9]+, wrong 0$" || { echo "ERROR: e2e did not run in full"; rc=1; }

lap "audit / supply chain"
cargo audit 2>&1 | tail -3 ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1
cargo deny check 2>&1 | grep -E "^error|advisories|bans|licenses|sources" | tail -5 ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1
(cd ui && npm audit --omit=dev --audit-level=moderate 2>&1 | tail -2) ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1
(cd e2e && npm audit --audit-level=moderate 2>&1 | tail -2) ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1
lap "no changes in git"
git_unchanged "$git_before" || rc=1
lap "end"
printf "== time per step\n$TIMES  %-34s %4ds\n" "total" $((SECONDS - T_ALL))
echo "check-all rc=$rc"
exit $rc
