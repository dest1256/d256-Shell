#!/usr/bin/env bash
# Old terminal benchmark (xterm.js): docker exec -u dev devcontainer-dev-1 bash /workspaces/shellport/rust/parity/bench/run-old-bench.sh
set -euo pipefail
export PATH=/opt/tools/bin:/usr/local/cargo/bin:$PATH
export NODE_PATH=/workspaces/shellport/e2e/node_modules
cd /workspaces/shellport/e2e
npx playwright test --config ../rust/parity/bench/playwright.config.ts "$@"
