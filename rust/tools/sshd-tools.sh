#!/usr/bin/env bash
# Build and start the TEST container "sshd-tools" (sshd-password + htop vim mc tmux less nano) on the network of the test servers.
# Usage: bash rust/tools/sshd-tools.sh [up|down]     (down removes only this container)
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
case "${1:-up}" in
  up)
    docker build -q -t d256-sshd-tools:local -f "$here/../docker/Dockerfile.sshd-tools" "$here/../docker"
    docker rm -f d256-sshd-tools >/dev/null 2>&1 || true
    docker run -d --name d256-sshd-tools --network devcontainer_default --network-alias sshd-tools \
      -e MODE=password -e LOG_NAME=sshd-tools d256-sshd-tools:local ;;
  down) docker rm -f d256-sshd-tools ;;
esac
