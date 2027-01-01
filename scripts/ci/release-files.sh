#!/bin/bash
# The files of a release, one on a line: release.yml makes none without all of them, release.sh compares them afterwards.
v=${1:?X.Y.Z}
printf '%s\n' d256Shell.zip SHA256SUMS-windows.txt d256Shell-arm64.zip SHA256SUMS-windows-arm64.txt \
  "d256shell-$v-linux-x86_64.tar.gz" "d256shell_${v}_amd64.deb" PKGBUILD SHA256SUMS.txt d256shell.desktop LICENSE \
  "d256shell-$v-linux-aarch64.tar.gz" "d256shell_${v}_arm64.deb" PKGBUILD-aarch64 SHA256SUMS-linux-arm64.txt
