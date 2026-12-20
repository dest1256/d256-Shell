#!/usr/bin/env bash
# Build the image once and run a command in it (workspace mounted at /work, cargo registry and target in named volumes).
# Usage:  bash rust/docker/dev.sh build            - build the image
#         bash rust/docker/dev.sh cargo test       - any command inside the container
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
img=${D256_IMAGE:-d256-rust-dev:local}   # D256_IMAGE=d256-rust-dev-perf:local for perf/valgrind (Dockerfile.perf)
if [ "${1:-}" = build ]; then exec docker build -t "$img" "$here"; fi
export MSYS_NO_PATHCONV=1
# D256_SSH_TESTS=1: join the network of the test sshd containers (tests only; never real servers) and mount their key/log volumes
extra=()
if [ -n "${D256_SSH_TESTS:-}" ]; then
  extra=(--network devcontainer_default -v devcontainer_testkeys:/testkeys:ro -v devcontainer_sshlogs:/sshlogs:ro -e D256SHELL_TEST_SSH=1)
fi
# D256_OLD_SSH=ubuntu2004|buster: the tests see an OLD OpenSSH client (tools/oldssh.sh builds it into a volume) as D256_OLD_SSH_DIR
cmd=("$@")
if [ -n "${D256_OLD_SSH:-}" ]; then
  extra+=(-v "d256-oldssh-${D256_OLD_SSH}:/oldssh:ro" -e D256_OLD_SSH_DIR=/oldssh)
  # hops of ProxyJump start the program named "ssh" from PATH: the old one must come first there
  cmd=(sh -c 'PATH=/oldssh/bin:$PATH; exec "$@"' sh "$@")
fi
# D256_DOCKER_EXTRA: more docker run options, e.g. "--security-opt seccomp=unconfined --cap-add SYS_ADMIN" for perf
exec docker run --rm -t --init ${D256_DOCKER_EXTRA:-} "${extra[@]}" \
  -v "$root":/work \
  -v d256rust-cargo:/home/dev/.cargo \
  -v d256rust-target:/build \
  -e RUST_BACKTRACE=1 -e XDG_RUNTIME_DIR=/tmp -e D256_KEEPALIVE_DIR -e D256_FIXTURE_MASTER -e UPDATE_SNAPSHOTS -e FUZZ -e TARGETS \
  "$img" "${cmd[@]}"
