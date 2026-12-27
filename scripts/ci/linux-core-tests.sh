#!/bin/bash
# Runs as root in the `ci-test` service of .devcontainer/docker-compose.yml (the sshd containers beside it); the tests
# themselves run as an ordinary user. Unit tests, integration tests and terminal tests of the core, on any processor.
#   docker compose -f .devcontainer/docker-compose.yml --profile ci-test run --rm ci-test
set -uo pipefail
# uid 1000: the test keys that the key server writes belong to it
id tester >/dev/null 2>&1 || useradd -m -s /bin/bash -u 1000 tester
mkdir -p /ci-build && chown tester /ci-build
# Every suite runs even when one before it failed; the logs are left in ci-logs/ of the project.
logs=/workspaces/shellport/ci-logs
mkdir -p "$logs"
rc=0
# run <log name> <command...>, as the ordinary user; a skipped SSH test counts as a failure
run() {
  local name=$1; shift
  echo "== $name"
  runuser -u tester -- env PATH="$PATH" RUSTUP_HOME="$RUSTUP_HOME" CARGO_HOME=/ci-build/cargo CARGO_TARGET_DIR=/ci-build/target \
    CARGO_PROFILE_DEV_DEBUG=line-tables-only D256SHELL_TEST_SSH=1 D256SHELL_TEST_LOGS=/sshlogs \
    DEVBRIDGE_BIN=/ci-build/target/debug/d256shell-devbridge \
    bash -c 'cd /workspaces/shellport && exec "$@"' bash "$@" 2>&1 | tee "$logs/$name.log"
  [ "${PIPESTATUS[0]}" = 0 ] || { rc=1; echo "== $name FAILED"; }
  if grep -q SKIPPED "$logs/$name.log"; then rc=1; echo "== $name: SSH tests were skipped"; fi
}
uname -m
run unit cargo test --locked --no-fail-fast -p d256shell-core --lib
# local shells and the monitor of this computer are in local_features
run integration cargo test --locked --no-fail-fast -p d256shell-core --test '*' -- --test-threads=1
run terminal cargo test --locked --no-fail-fast -p d256shell-devbridge --test terminal -- --test-threads=1
bash /workspaces/shellport/scripts/ci/test-summary.sh "$logs/unit.log" "$logs/integration.log" "$logs/terminal.log"
exit $rc
