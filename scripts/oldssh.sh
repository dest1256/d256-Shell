#!/bin/bash
# Host side (Git Bash / Linux with docker): build an OLD OpenSSH client for the tests and put it into the dev container.
#   bash scripts/oldssh.sh ubuntu2004   # OpenSSH 8.2p1
#   bash scripts/oldssh.sh buster       # OpenSSH 7.9p1
# Result in the container: /home/dev/.cache/oldssh/<name>/bin/ssh (a wrapper-free, patched binary that runs with its own libraries).
# Run the tests then with:  D256_OLD_SSH=/home/dev/.cache/oldssh/<name>/bin/ssh bash scripts/test-term.sh old_
# Only builds an image and copies files; nothing is deleted (an existing copy of the same name is replaced in place).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
name=${1:?ubuntu2004 or buster}
case "$name" in
  ubuntu2004) base=ubuntu:20.04 ;;
  buster) base=debian:buster ;;
  *) echo "unknown $name"; exit 1 ;;
esac
dev=${D256_DEV_CONTAINER:-devcontainer-dev-1}
dest=/home/dev/.cache/oldssh/$name
img=d256-oldssh:$name
export MSYS_NO_PATHCONV=1
. "$here/docker.sh"
ctx="$here/../.devcontainer"
command -v cygpath >/dev/null 2>&1 && ctx="$(cygpath -m "$ctx")" # Git Bash: docker.exe wants a Windows path
docker build -q -t "$img" --build-arg BASE=$base -f "$ctx/Dockerfile.oldssh" "$ctx" >/dev/null
# in the old system: copy the files ssh needs, point the binary at the old loader and libraries (by their FINAL path in the
# dev container; DT_RPATH also covers libraries loaded later), then stream the result into the dev container
docker run --rm "$img" sh -c "
  set -e
  mkdir -p /stage/root
  for d in lib lib64 usr/lib usr/bin/ssh usr/bin/ssh-keygen etc/ssh; do
    [ -e /\$d ] && mkdir -p /stage/root/\$(dirname \$d) && cp -a /\$d /stage/root/\$d
  done
  ld=\$(ls /stage/root/lib/x86_64-linux-gnu/ld-*.so | head -1)
  patchelf --set-interpreter $dest/root\${ld#/stage/root} --force-rpath \
    --set-rpath $dest/root/lib/x86_64-linux-gnu:$dest/root/usr/lib/x86_64-linux-gnu /stage/root/usr/bin/ssh
  mkdir -p /stage/bin && ln -sf $dest/root/usr/bin/ssh /stage/bin/ssh
  chmod -R a+rX /stage
  tar -C /stage -cf - ." | docker exec -i -u dev "$dev" bash -c "mkdir -p $dest && tar -C $dest -xf -"
docker exec -u dev "$dev" "$dest/bin/ssh" -V
