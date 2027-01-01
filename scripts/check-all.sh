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

lap "unit tests"
cargo test --locked -p d256shell-core --lib 2>&1 | grep -E "^test result|FAILED|panicked" ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1

lap "integration tests (docker sshd, single thread: they count sshd log lines)"
out=$(cargo test --locked -p d256shell-core --test '*' -- --test-threads=1 2>&1)
echo "$out" >"$logs/integration.log"
echo "$out" | grep -E "^test result|FAILED|panicked"
echo "$out" | grep -q "SKIPPED" && { echo "ERROR: integration tests were skipped"; rc=1; }
echo "$out" | grep -q "test result: FAILED" && rc=1

lap "terminal tests (real ssh in a PTY; this package's binary is the askpass helper)"
tout=$(cargo test --locked -p d256shell-devbridge --test terminal -- --test-threads=1 2>&1)
echo "$tout" >"$logs/terminal.log"
echo "$tout" | grep -E "^test result|FAILED|panicked"
echo "$tout" | grep -q "SKIPPED" && { echo "ERROR: terminal tests were skipped"; rc=1; }
echo "$tout" | grep -q "test result: FAILED" && rc=1

lap "old OpenSSH clients (8.2, 7.9)"
for n in ubuntu2004 buster; do
  oldssh="$HOME/.cache/oldssh/$n/bin/ssh"
  if [ ! -x "$oldssh" ]; then echo "ERROR: $oldssh is missing: run  bash scripts/oldssh.sh $n  on the host"; rc=1; continue; fi
  oout=$(D256_OLD_SSH="$oldssh" cargo test --locked -p d256shell-devbridge --test old_clients -- --test-threads=1 2>&1)
  echo "$n ($("$oldssh" -V 2>&1 | cut -d, -f1)):"; echo "$oout" | grep -E "^test result|FAILED|panicked"
  echo "$oout" | grep -q "SKIPPED" && { echo "ERROR: old-client tests were skipped"; rc=1; }
  echo "$oout" | grep -q "test result: FAILED" && rc=1
  # jump hosts (generated ssh_config) with this old client
  jout=$(D256_OLD_SSH="$oldssh" cargo test --locked -p d256shell-devbridge --test jumps -- --test-threads=1 2>&1)
  echo "$oout" >"$logs/$n.log"; echo "$jout" >"$logs/$n-jumps.log"
  echo "$n jumps:"; echo "$jout" | grep -E "^test result|FAILED|panicked"
  echo "$jout" | grep -q "test result: FAILED" && rc=1
done
# jump hosts with the ssh of the dev container (OpenSSH 9.x)
jout=$(cargo test --locked -p d256shell-devbridge --test jumps -- --test-threads=1 2>&1)
echo "$jout" >"$logs/jumps.log"
echo "OpenSSH 9.x jumps:"; echo "$jout" | grep -E "^test result|FAILED|panicked"
echo "$jout" | grep -q "SKIPPED" && { echo "ERROR: jump tests were skipped"; rc=1; }
echo "$jout" | grep -q "test result: FAILED" && rc=1

lap "e2e"
eout=$(bash scripts/test-e2e.sh 2>&1)
echo "$eout" >"$logs/e2e.log"
echo "$eout" | grep -E "passed|failed|✘|Error"
echo "$eout" | grep -qE "^ +[0-9]+ (failed|flaky)|✘|Error:" && rc=1
echo "$eout" | grep -qE "^ +[0-9]+ passed" || rc=1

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
