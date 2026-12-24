#!/bin/bash
# Linux packages (run in the Ubuntu-22.04 based container):
#   cd .devcontainer && docker compose --profile linux run --rm linux bash scripts/build-linux.sh
# Output: dist/linux/ d256shell-<ver>-linux-x86_64.tar.gz (portable), d256shell_<ver>_amd64.deb, PKGBUILD for Arch,
# (on an ARM64 machine: ...-linux-aarch64.tar.gz, ..._arm64.deb, PKGBUILD-aarch64)
# SHA256SUMS. The binary needs glibc >= 2.34 and WebKitGTK 4.1 only.
set -e
cd "$(dirname "$0")/.."
VER=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)"/\1/')
OUT=${OUT:-dist/linux}
# x86_64 keeps every name it had; aarch64 files never collide with them in a release
ARCH=$(uname -m)
case "$ARCH" in
  x86_64) DEB=amd64; PKGFILE=PKGBUILD; SUMS=SHA256SUMS.txt; MAKEPKG='makepkg -si' ;;
  aarch64) DEB=arm64; PKGFILE=PKGBUILD-aarch64; SUMS=SHA256SUMS-linux-arm64.txt; MAKEPKG='makepkg -p PKGBUILD-aarch64 -si' ;;
  *) echo "no packages for $ARCH" >&2; exit 1 ;;
esac
rm -rf "$OUT" && mkdir -p "$OUT"

# the lock file lists the native packages of x86_64 only: on ARM64 the same versions are added for it (official packages)
(cd ui && npm ci --silent && if [ "$ARCH" = aarch64 ]; then npm install --no-save --ignore-scripts --no-audit --silent @typescript/typescript-linux-arm64@7.0.2 @rolldown/binding-linux-arm64-gnu@1.2.15 lightningcss-linux-arm64-gnu@1.33.0; fi && npm run build 2>&1 | tail -2)
cargo build --release --locked -p d256shell --features custom-protocol 2>&1 | grep -E "^error|warning: unused|Finished"
BIN=${CARGO_TARGET_DIR:-target}/release/d256shell
strip "$BIN" 2>/dev/null || true

# ---- portable tar.gz: binary + empty data folder (its presence switches the program to portable mode)
P=$OUT/d256shell
mkdir -p "$P/data"
cp "$BIN" "$P/d256shell"
cp packaging/linux/d256shell.desktop packaging/linux/README-linux.txt LICENSE NOTICE src-tauri/icons/128x128.png "$P/"
cp ui/src/licenses.txt "$P/THIRD-PARTY.txt"
[ "$ARCH" = x86_64 ] || sed -i '1s/(x86_64)/(ARM64)/' "$P/README-linux.txt"
tar -C "$OUT" -czf "$OUT/d256shell-$VER-linux-$ARCH.tar.gz" d256shell
rm -rf "$P"

# ---- .deb (Ubuntu / Debian)
D=$(mktemp -d)
install -Dm755 "$BIN" "$D/usr/bin/d256shell"
install -Dm644 packaging/linux/d256shell.desktop "$D/usr/share/applications/d256shell.desktop"
install -Dm644 src-tauri/icons/32x32.png "$D/usr/share/icons/hicolor/32x32/apps/d256shell.png"
install -Dm644 src-tauri/icons/128x128.png "$D/usr/share/icons/hicolor/128x128/apps/d256shell.png"
install -Dm644 "src-tauri/icons/128x128@2x.png" "$D/usr/share/icons/hicolor/256x256/apps/d256shell.png"
install -Dm644 LICENSE "$D/usr/share/doc/d256shell/LICENSE"
install -Dm644 NOTICE "$D/usr/share/doc/d256shell/NOTICE"
install -Dm644 ui/src/licenses.txt "$D/usr/share/doc/d256shell/THIRD-PARTY.txt"
{ cat NOTICE; echo; cat LICENSE; } > "$D/usr/share/doc/d256shell/copyright"
mkdir -p "$D/DEBIAN"
SIZE=$(du -ks "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<EOF
Package: d256shell
Version: $VER
Section: net
Priority: optional
Architecture: $DEB
Depends: libwebkit2gtk-4.1-0, libgtk-3-0, openssh-client
Installed-Size: $SIZE
Maintainer: dest1256
Homepage: https://github.com/dest1256
Description: Portable SSH client with terminal, SFTP explorer and editor
 d256 Shell uses the system OpenSSH client for the terminal, keeps passwords in an
 encrypted vault, and offers an SFTP file explorer and a built-in text editor.
EOF
dpkg-deb --root-owner-group -Zxz -b "$D" "$OUT/d256shell_${VER}_$DEB.deb" >/dev/null
rm -rf "$D"

# ---- Arch: PKGBUILD that installs the prebuilt tarball (checksum filled in)
SUM=$(sha256sum "$OUT/d256shell-$VER-linux-$ARCH.tar.gz" | cut -d' ' -f1)
sed -e "s/@VER@/$VER/g" -e "s/@SUM@/$SUM/" -e "s/@ARCH@/$ARCH/g" -e "s/@MAKEPKG@/$MAKEPKG/" packaging/arch/PKGBUILD.in > "$OUT/$PKGFILE"
cp packaging/linux/d256shell.desktop LICENSE "$OUT/"

(cd "$OUT" && sha256sum d256shell-$VER-linux-$ARCH.tar.gz d256shell_${VER}_$DEB.deb > $SUMS && cat $SUMS)
ls -l "$OUT"
