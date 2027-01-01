#!/bin/bash
# The first job of release.yml: may this tag be built?   release-gate.sh X.Y.Z   (a full clone with the tag; GH_TOKEN)
set -uo pipefail
cd "$(dirname "$0")/../.."
. scripts/ci/release-lib.sh
v=${1:?X.Y.Z}
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "::error::v$v is not a version tag"; exit 1; }
c=$(git rev-parse -q --verify "refs/tags/v$v^{commit}") || { echo "::error::no tag v$v"; exit 1; }
rc=0
check() { local what=$1; shift; if "$@"; then echo "ok: $what"; else echo "::error::$what: NO"; rc=1; fi; }
check "the commit $c is in main" git merge-base --is-ancestor "$c" origin/main
check "the version of the files is $v" version_ok "$c" "$v"
check "CHANGELOG.md has $v with a date" changelog_ok "$c" "$v"
check "build and arm64 of this commit are green" ci_ok "$c" "$v"
exit $rc
