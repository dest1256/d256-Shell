#!/bin/bash
# Release of a finished version branch. ONLY after the owner of the project said so for this version (CLAUDE.md, "Релиз").
#   bash scripts/release.sh X.Y.Z --dry-run                    every check, nothing is sent
#   bash scripts/release.sh X.Y.Z --windows-unchecked "TEXT"   the release; TEXT: what nobody tried by hand on Windows, as it
#                                                              was told to the owner before ("nothing" if all was tried)
# Checks (the same as release.yml): the branch X.Y.Z on GitHub follows main, build and arm64 of its commit are green, CHANGELOG
# has the version with a date, the files have the version, the tag is new. Then main is moved to that commit (fast-forward
# only, never forced), the tag is pushed, the build is waited for and the files of the release are compared.
# Started again after an interruption it goes on from where it was: a tag that is already on this commit is not made again.
set -uo pipefail
cd "$(dirname "$0")/.."
. scripts/ci/release-lib.sh
usage() { sed -n '3,5s/^# *//p' "$0"; exit 2; }
v=""; dry=0; unchecked=""
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry=1 ;;
    --windows-unchecked) unchecked=${2:-}; [ $# -gt 1 ] && shift ;;
    -*) usage ;;
    *) [ -z "$v" ] || usage; v=$1 ;;
  esac
  shift
done
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || usage
for t in git curl jq sha256sum; do command -v $t >/dev/null || { echo "$t is needed"; exit 2; }; done
tag="v$v"; rc=0
check() { local what=$1; shift; if "$@"; then echo "ok   $what"; else echo "NO   $what"; rc=1; fi; }
remote_ref() { git ls-remote origin "$1" | cut -f1; }

git fetch -q --no-tags origin "+refs/heads/$v:refs/remotes/origin/$v" "+refs/heads/main:refs/remotes/origin/main" ||
  { echo "NO   the branches $v and main are on GitHub"; exit 1; }
c=$(git rev-parse "origin/$v"); main=$(git rev-parse origin/main)
echo "release $v: commit ${c:0:12}, main ${main:0:12}"
unpushed() { ! git rev-parse -q --verify "refs/heads/$v" >/dev/null || [ "$(git rev-parse "refs/heads/$v")" = "$c" ]; }
check "the local branch $v is the one on GitHub" unpushed
check "main can be fast-forwarded to it" git merge-base --is-ancestor "$main" "$c"
check "the version of the files is $v" version_ok "$c" "$v"
check "CHANGELOG.md has $v with a date" changelog_ok "$c" "$v"
check "build and arm64 of this commit are green" ci_ok "$c" "$v"
# for an annotated tag ^{} is the commit; an unreachable GitHub must not look like "no tag"
tags=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}") || { echo "NO   GitHub answers"; exit 1; }
tagged=$(tail -1 <<<"$tags" | cut -f1)
tag_ok() { [ -z "$tagged" ] || [ "$tagged" = "$c" ]; }
check "the tag $tag is free (or already on this commit)" tag_ok
if [ -n "$unchecked" ]; then echo "     not tried by hand on Windows: $unchecked"
elif [ $dry = 1 ]; then echo "note tell the owner what was not tried by hand on Windows, before the release"
else echo "NO   --windows-unchecked \"...\" is given"; rc=1; fi
[ $rc = 0 ] || { echo "No release: see NO above. Nothing was sent."; exit 1; }

if [ $dry = 1 ]; then
  echo "dry run: would push ${c:0:12} to main (fast-forward), push the tag $tag, wait for release.yml and compare:"
  bash scripts/ci/release-files.sh "$v" | sed 's/^/  /'
  exit 0
fi

if [ "$main" != "$c" ]; then
  git push origin "$c:refs/heads/main" || { echo "main was not moved; no tag was made"; exit 1; }
fi
if [ -z "$tagged" ]; then
  have=$(git rev-parse -q --verify "refs/tags/$tag^{commit}" || true)
  if [ -z "$have" ]; then git tag -a "$tag" -m "d256 Shell $v" "$c" || exit 1
  elif [ "$have" != "$c" ]; then echo "a local tag $tag is on another commit (${have:0:12})"; exit 1; fi
  git push origin "refs/tags/$tag" || { echo "main is moved, the tag was not accepted: start the script again"; exit 1; }
fi

echo "waiting for release.yml (about an hour)"
end=$((SECONDS + ${RELEASE_WAIT:-10800})); last=""
while :; do
  run=$(gh_api "actions/workflows/release.yml/runs?branch=$tag&head_sha=$c&event=push&per_page=20" |
    jq -r '.workflow_runs | sort_by(.created_at) | last | if . == null then "not started" else "\(.status)/\(.conclusion) \(.html_url)" end') || run="no answer"
  [ "$run" = "$last" ] || { echo "  $(date +%T) $run"; last=$run; }
  case "$run" in
    completed/success*) break ;;
    completed/*) echo "The build of $tag failed. The tag stays where it is: a mistake is corrected by a new version."; exit 1 ;;
  esac
  [ $SECONDS -lt $end ] || { echo "no result in time: start the script again to go on waiting"; exit 1; }
  sleep "${RELEASE_POLL:-60}"
done

d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
gh_api "releases/tags/$tag" >"$d/release.json" || { echo "there is no release $tag"; exit 1; }
bash scripts/ci/release-files.sh "$v" | sort >"$d/want"
jq -r '.assets[].name' "$d/release.json" | sort >"$d/have"
diff "$d/want" "$d/have" >"$d/diff" || { echo "the files of the release are not the expected ones (< missing, > unexpected):"; grep '^[<>]' "$d/diff"; exit 1; }
mkdir "$d/files"
while IFS=$'\t' read -r name url size; do
  curl -fsSL --retry 3 -o "$d/files/$name" "$url" && [ "$(stat -c %s "$d/files/$name")" = "$size" ] && [ "$size" -gt 0 ] ||
    { echo "$name could not be downloaded whole"; exit 1; }
done < <(jq -r '.assets[] | [.name, .browser_download_url, .size] | @tsv' "$d/release.json")
cat "$d"/files/SHA256SUMS*.txt | tr -d '\r' >"$d/sums"
(cd "$d/files" && sha256sum -c "$d/sums") || { echo "a checksum of the release is wrong"; exit 1; }
for f in $(grep -E '\.(zip|deb|gz)$' "$d/want"); do
  grep -q "  \*\{0,1\}$f\$" "$d/sums" || { echo "$f has no checksum"; exit 1; }
done
echo "released: $(jq -r .html_url "$d/release.json")"
