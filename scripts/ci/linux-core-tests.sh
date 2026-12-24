#!/bin/bash
# Runs as root in the `ci-test` service of .devcontainer/docker-compose.yml (the sshd containers beside it); the tests
# themselves run as an ordinary user. Unit tests, integration tests and terminal tests of the core, on any processor.
#   docker compose -f .devcontainer/docker-compose.yml --profile ci-test run --rm ci-test
set -euo pipefail
# uid 1000: the test keys that the key server writes belong to it
id tester >/dev/null 2>&1 || useradd -m -s /bin/bash -u 1000 tester
mkdir -p /ci-build && chown tester /ci-build
exec runuser -u tester -- env PATH="$PATH" RUSTUP_HOME="$RUSTUP_HOME" CARGO_HOME=/ci-build/cargo CARGO_TARGET_DIR=/ci-build/target \
  CARGO_PROFILE_DEV_DEBUG=line-tables-only D256SHELL_TEST_SSH=1 D256SHELL_TEST_LOGS=/sshlogs bash -c '
    set -euo pipefail
    cd /workspaces/shellport
    export DEVBRIDGE_BIN=$CARGO_TARGET_DIR/debug/d256shell-devbridge
    uname -m
    echo "== unit tests"
    cargo test --locked -p d256shell-core --lib
    echo "== integration tests (local shells and the monitor of this computer are in local_features)"
    cargo test --locked -p d256shell-core --test "*" -- --test-threads=1 2>&1 | tee /ci-build/integration.log
    ! grep -q SKIPPED /ci-build/integration.log
    echo "== terminal tests"
    cargo test --locked -p d256shell-devbridge --test terminal -- --test-threads=1 2>&1 | tee /ci-build/terminal.log
    ! grep -q SKIPPED /ci-build/terminal.log
  '
