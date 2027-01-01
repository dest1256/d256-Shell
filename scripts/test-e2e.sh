#!/bin/bash
# Build UI + devbridge, then run Playwright e2e (dev container).
set -eo pipefail # "| tail" must not hide how Playwright ended
cd "$(dirname "$0")/.."
. scripts/in-dev.sh
. scripts/env.sh
. scripts/npm.sh
ui_build
cargo build --locked -p d256shell-devbridge
npm_deps e2e
cd e2e
ls "$PLAYWRIGHT_BROWSERS_PATH"/chromium-* >/dev/null 2>&1 || npx playwright install chromium
# spec files run in E2E_WORKERS parallel workers (scripts/env.sh), each with its own bridge ports; 1 gives a serial run
npx playwright test "$@" 2>&1 | tail -60
