#!/bin/bash
# Host side: run a command in the dev container of THIS clone; everything it needs is made first (images,
# containers, old ssh clients). The check and test scripts call it by themselves on the host (in-dev.sh).
#   bash scripts/dev.sh bash scripts/make-dist.sh
# Limits of the machine (also as lines of .devcontainer/.env):
#   D256_CPUS=3 D256_MEMORY=6g   processors and memory of the dev container      D256_JOBS=3   parallel jobs of cargo
#   E2E_WORKERS=2                parallel browsers of the e2e tests
# The dev image is built only when its Dockerfile changed, never because of a limit or of another clone.
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || { sed -n '2,9s/^# \{0,1\}//p' "$0"; exit 1; }
export MSYS_NO_PATHCONV=1
. scripts/docker.sh
if [ "$(uname -s)" = Linux ] && [ "$(id -u)" != 1000 ]; then
  echo "WARNING: the dev container works as user 1000, you are $(id -u): it may be unable to write into $PWD" >&2
fi
dc() { docker compose -f .devcontainer/docker-compose.yml "$@"; }

D256_DOCKERFILE_SUM=$(cat .devcontainer/Dockerfile .devcontainer/fonts-local.conf | sha256sum | cut -d' ' -f1)
export D256_DOCKERFILE_SUM
image="$(dc config --format json | sed -n 's/^ *"name": "\([^"]*\)",\{0,1\}$/\1/p' | head -1)-dev"
have=$(docker image inspect -f '{{index .Config.Labels "d256.dockerfile"}}' "$image" 2>/dev/null || true)
if [ "$have" != "$D256_DOCKERFILE_SUM" ]; then
  echo "dev.sh: building the dev image (new or changed Dockerfile; the first time takes 15-20 minutes)"
  dc build dev
fi
dc build --quiet $(dc config --services | grep '^sshd-')
dc up -d --no-build --quiet-pull dev 2>&1 | grep -iE 'error|recreated' || true
id=$(dc ps -q dev)
[ -n "$id" ] || { echo "dev.sh: the dev container did not start"; dc ps -a; exit 1; }
for n in ubuntu2004 buster; do
  docker exec "$id" test -x "/home/dev/.cache/oldssh/$n/bin/ssh" || D256_DEV_CONTAINER=$id bash scripts/oldssh.sh "$n"
done
tty=(); [ -t 0 ] && [ -t 1 ] || tty=(-T)
env=(); for n in LINES_MAX DIST; do [ -z "${!n:-}" ] || env+=(-e "$n=${!n}"); done
dc exec "${tty[@]}" "${env[@]}" dev "$@"
