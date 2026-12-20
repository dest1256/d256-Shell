#!/usr/bin/env bash
# Stage 2: reference screenshots of the old UI, 1280x800, dark and light theme.
# Runs in the dev container (docker compose service "dev"): the old core behind devbridge + the test sshd containers only.
#   docker exec -w /workspaces/shellport devcontainer-dev-1 bash rust/parity/capture/../run-reference.sh [dark|light|both]
set -euo pipefail
export PATH=/opt/tools/bin:/usr/local/cargo/bin:$PATH
cd /workspaces/shellport/e2e
export NODE_PATH=/workspaces/shellport/e2e/node_modules
which=${1:-both}
themes=(dark light); [ "$which" != both ] && themes=("$which")
for th in "${themes[@]}"; do
  [ -n "${KEEP:-}" ] || rm -rf "/workspaces/shellport/rust/parity/reference/$th" "/workspaces/shellport/rust/parity/reference/manifest-$th.jsonl"
  REF_THEME=$th npx playwright test --config ../rust/parity/capture/playwright.config.ts "${@:2}"
done
