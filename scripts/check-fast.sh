#!/bin/bash
# Fast gate (dev container, under 2 minutes with a warm build): formatting, clippy of the Linux crates, i18n catalogs,
# TypeScript, unit tests of the core. NOT run here: the Windows clippy (cargo xwin), the tests that need the docker
# servers (integration, terminal, e2e) and the audits: those are scripts/check-all.sh.
#   On the host the same command starts the containers first (scripts/dev.sh).
cd "$(dirname "$0")/.."
. scripts/in-dev.sh
. scripts/env.sh
. scripts/npm.sh
git_before=$(git_state)
rc=0
noise='^ *Compiling\|^ *Checking\|^ *Downloaded\|^ *Downloading'
T_ALL=$SECONDS
step() { echo "== $1 ($((SECONDS - T_ALL))s)"; }

step "format"
cargo fmt --all --check || rc=1

step "clippy (Linux crates)"
cargo clippy --locked -p d256shell-core -p d256shell-devbridge --all-targets -- -D warnings 2>&1 | grep -v "$noise" | tail -15
[ "${PIPESTATUS[0]}" = 0 ] || rc=1

step "i18n catalogs"
node scripts/check-i18n.mjs | tail -2 ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1

step "TypeScript"
(npm_deps ui && cd ui && npx --no-install tsc --noEmit) || rc=1

step "unit tests of the core"
node scripts/counted-test.mjs --locked -p d256shell-core --lib 2>&1 | grep -E "^test result|FAILED|panicked|^count" ; [ "${PIPESTATUS[0]}" = 0 ] || rc=1

git_unchanged "$git_before" || rc=1
echo "check-fast rc=$rc in $((SECONDS - T_ALL))s"
exit $rc
