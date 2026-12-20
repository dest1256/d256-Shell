#!/usr/bin/env bash
# Rebuilds the reference frames of the OLD version (they are not kept in git): parity/reference/{dark,light}/*.png, the manifests
# and parity/reference/titlebar/*.png. One command, from the project root, in Git Bash:
#     bash rust/parity/rebuild-reference.sh
# Needs the dev container of the old version (docker compose, service "dev", image built from .devcontainer/Dockerfile: it carries
# Noto Sans / JetBrains Mono / CJK, the fonts the frames are taken with) and the test sshd containers. Takes ~8 minutes.
# The frames show the old code of the project checkout (the old version, 1.9.1 at the time of writing). D256_DEV_CONTAINER names another container.
set -euo pipefail
export MSYS_NO_PATHCONV=1
C=${D256_DEV_CONTAINER:-devcontainer-dev-1}
docker exec -u dev -w /workspaces/shellport "$C" bash -c '
  set -euo pipefail
  fc-match sans-serif | grep -qi "noto sans" || { echo "the image has no Noto Sans: rebuild the dev image from .devcontainer/Dockerfile" >&2; exit 1; }
  # own target folder: /build of this container is the volume of the Rust build
  export CARGO_TARGET_DIR=/tmp/oldtarget DEVBRIDGE_BIN=/tmp/oldtarget/debug/d256shell-devbridge
  (cd ui && { [ -d node_modules ] || npm ci --silent; } && npm run build)
  cargo build --locked -p d256shell-devbridge
  bash rust/parity/run-reference.sh both
  (cd e2e && { [ -d node_modules ] || npm ci --silent; }
   rm -rf screenshots/titlebar-ref
   TB_PHASE=ref TB_ASSERT=0 npx playwright test titlebar.spec.ts -g "title bar: [0-9]+ tabs at")
  rm -rf rust/parity/reference/titlebar && mkdir -p rust/parity/reference/titlebar
  cp e2e/screenshots/titlebar-ref/*.png rust/parity/reference/titlebar/
  ls rust/parity/reference/dark | wc -l
'
echo "reference frames rebuilt in rust/parity/reference/"
