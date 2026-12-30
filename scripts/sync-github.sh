#!/bin/bash
# Assemble the `github/` folder: everything that goes into the GitHub repository (sources, licences, docs, workflows)
# and, separately in github/releases/, the finished builds to attach to a GitHub Release (not committed: .gitignore).
# Run after the builds: scripts/make-dist.sh (Windows) and scripts/build-linux.sh (Linux).
set -e
cd "$(dirname "$0")/.."
VER=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)"/\1/')
G=github
mkdir -p "$G"
# The Rust rewrite (rust/ and its Windows CI job) lives only in the branch `rust-ci`; any other branch (main) gets the old program only
BRANCH=$(git -C "$G" branch --show-current 2>/dev/null || true)
RUST_EXCLUDE="--exclude=./rust --exclude=./.github/workflows/windows-rust.yml"
[ "$BRANCH" = "rust-ci" ] && RUST_EXCLUDE=""
echo "branch of $G: ${BRANCH:-unknown}${RUST_EXCLUDE:+ (rust/ is not copied)}"
# sources are replaced as a whole (so renamed / deleted files do not linger); the GitHub-only files
# (README.md, .gitignore, docs/, .github/ISSUE_TEMPLATE) stay
rm -f "$G"/COPYRIGHT   # old private-repository notice file
rm -rf "$G"/crates "$G"/src-tauri "$G"/ui "$G"/e2e "$G"/test-server "$G"/packaging "$G"/scripts "$G"/.devcontainer "$G"/.cargo "$G"/.github/workflows "$G"/releases
tar cf - $RUST_EXCLUDE --exclude=node_modules --exclude=./ui/dist --exclude=target --exclude=./dist --exclude=./dist-dev --exclude=./mockups --exclude=./github --exclude=./.claude \
  --exclude=test-results --exclude=./ci-logs --exclude=./e2e/screenshots --exclude=./PROMPT.md --exclude='./release-notes-*.md' --exclude=./REWRITE_TO_RUST.md --exclude=./src-tauri/gen \
  --exclude='./CHECKLIST*.md' --exclude=./new_files --exclude=./demo-v1.1.html --exclude=./demo-v1.3.html --exclude=./demo-v1.6.html --exclude=./demo-v1.7.html --exclude=./README.md --exclude=./.gitignore --exclude=./.git . | tar xf - -C "$G"
# the README of the repository mentions the package file names: keep them at the current version
perl -pi -e "s/(d256shell[_-])\d+\.\d+\.\d+([_-](?:amd64|arm64|linux))/\${1}$VER\$2/g" "$G/README.md"
# builds for the Release page
mkdir -p "$G/releases"
# (only local builds of this version: an older one left in dist/ must not look like it; the release itself is built by release.yml)
if [ dist/d256Shell.zip -nt Cargo.toml ]; then
  cp dist/d256Shell.zip "$G/releases/" && cp dist/SHA256SUMS.txt "$G/releases/SHA256SUMS-windows.txt"
fi
if [ -f "dist/linux/d256shell-$VER-linux-x86_64.tar.gz" ]; then
  cp dist/linux/d256shell-$VER-linux-x86_64.tar.gz dist/linux/d256shell_${VER}_amd64.deb dist/linux/PKGBUILD "$G/releases/"
  cp dist/linux/d256shell.desktop dist/linux/LICENSE "$G/releases/"   # the PKGBUILD builds from these files
  cp dist/linux/SHA256SUMS.txt "$G/releases/SHA256SUMS-linux.txt"
fi
echo "github/ is ready for version $VER:"; ls "$G" "$G/releases"
