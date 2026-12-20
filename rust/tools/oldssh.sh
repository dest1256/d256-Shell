#!/usr/bin/env bash
# Build an old OpenSSH client into a docker volume (TEST only), for tests/old_clients.rs.
# Usage: bash rust/tools/oldssh.sh ubuntu2004|buster      -> volume d256-oldssh-<name>, wrapper bin/ssh inside it
# Run the tests with: D256_SSH_TESTS=1 D256_OLD_SSH=<name> bash rust/docker/dev.sh cargo test -p d256-app --test old_clients -- --test-threads=1
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
name=${1:?ubuntu2004 or buster}
case "$name" in
  ubuntu2004) base=ubuntu:20.04 ;;
  buster) base=debian:buster ;;
  *) echo "unknown $name"; exit 1 ;;
esac
img=d256-oldssh:$name
docker build -q -t "$img" --build-arg BASE=$base -f "$here/../docker/Dockerfile.oldssh" "$here/../docker"
export MSYS_NO_PATHCONV=1 # only for the in-container paths below
docker volume create d256-oldssh-$name >/dev/null
# the files of the old system (libraries, the loader, ssh) and a patched ssh that runs with them
docker run --rm -v d256-oldssh-$name:/out "$img" sh -c '
  set -e
  for d in lib lib64 usr etc/ssh etc/ld.so.cache; do [ -e /$d ] && mkdir -p /out/root/$(dirname $d) && cp -a /$d /out/root/$d; done
  mkdir -p /out/bin
  ld=$(ls /out/root/lib/x86_64-linux-gnu/ld-*.so | head -1)
  # ssh must run by itself (the hops of ProxyJump start it again by its own path): point the binary at the old loader and
  # old libraries (DT_RPATH also covers the libraries it loads later); the volume is always mounted at /oldssh
  patchelf --set-interpreter /oldssh${ld#/out} --force-rpath \
    --set-rpath /oldssh/root/lib/x86_64-linux-gnu:/oldssh/root/usr/lib/x86_64-linux-gnu /out/root/usr/bin/ssh
  ln -sf /oldssh/root/usr/bin/ssh /out/bin/ssh
  chmod -R a+rX /out'
echo "volume d256-oldssh-$name ready"
