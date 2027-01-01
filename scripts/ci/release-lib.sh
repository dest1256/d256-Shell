# Sourced by release-gate.sh (GitHub) and release.sh (by hand): the conditions of a release, the same in both places.
# Files are read from the commit, not from the working folder. Needs git, curl and jq.
REPO=${GITHUB_REPOSITORY:-dest1256/d256-Shell}
API=${GITHUB_API_URL:-https://api.github.com}

# GET of the GitHub API. The token (GH_TOKEN, or the file of D256_GH_TOKEN_FILE) goes in through stdin: it is neither
# printed nor on a command line. The token of the file is for GitHub only, whatever GITHUB_API_URL says.
gh_api() {
  local token=${GH_TOKEN:-} file=${D256_GH_TOKEN_FILE:-$HOME/.d256_gh_token}
  [ -n "$token" ] || [ "$API" != https://api.github.com ] || [ ! -r "$file" ] || token=$(tr -d '\r\n' <"$file")
  { [ -z "$token" ] || printf 'header = "Authorization: Bearer %s"\n' "$token"; } |
    curl -fsS --retry 3 --max-time 60 -K - -H 'Accept: application/vnd.github+json' "$API/repos/$REPO/$1"
}

# version_ok <commit> <X.Y.Z>: every file that bump-version.sh writes has this version
version_ok() {
  local c=$1 v=$2 rc=0 n
  local re=${v//./\\.}
  has() { # <file> <how many lines> <pattern>
    n=$(git show "$c:$1" | grep -cE "$3")
    [ "$n" = "$2" ] || { echo "  $1: the version is not $v"; rc=1; }
  }
  has Cargo.toml 1 "^version = \"$re\"\$"
  n=$(git show "$c:Cargo.lock" | grep -A1 -E '^name = "d256shell(-core|-devbridge)?"$' | grep -cE "^version = \"$re\"\$")
  [ "$n" = 3 ] || { echo "  Cargo.lock: the version is not $v"; rc=1; }
  for n in ui/package.json e2e/package.json src-tauri/tauri.conf.json; do has "$n" 1 "^  \"version\": \"$re\""; done
  for f in ui/package-lock.json e2e/package-lock.json; do
    [ "$(git show "$c:$f" | jq -r '.version, .packages[""].version' | sort -u)" = "$v" ] || { echo "  $f: the version is not $v"; rc=1; }
  done
  has src-tauri/d256shell.manifest 1 "version=\"$re\.0\".*com\.dest1256\.d256shell"
  n=$(git show "$c:README.md" | grep -oE 'd256shell[_-][0-9]+\.[0-9]+\.[0-9]+' | grep -vE "[_-]$re\$" | sort -u)
  [ -z "$n" ] || { echo "  README.md names other packages: $n"; rc=1; }
  return $rc
}

# changelog_ok <commit> <X.Y.Z>: the section exists, has a date and a text
changelog_ok() {
  local head body
  head=$(git show "$1:CHANGELOG.md" | awk -v v="$2" '$1 == "##" && $2 == v')
  [[ "$head" =~ ^"## $2 — "[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]] || { echo "  CHANGELOG.md: no heading \"## $2 — YYYY-MM-DD\" (found: ${head:-nothing})"; return 1; }
  body=$(git show "$1:CHANGELOG.md" | awk -v v="$2" '$1 == "##" && $2 == v { on = 1; next } on && /^## / { exit } on')
  if [ -z "${body//[[:space:]]/}" ] || grep -q '(describe the changes' <<<"$body"; then
    echo "  CHANGELOG.md: the section $2 is not written"; return 1
  fi
}

# ci_ok <commit> <X.Y.Z>: the newest run of build and of arm64 for this commit on its version branch succeeded
ci_ok() {
  local w run rc=0
  for w in build arm64; do
    run=$(gh_api "actions/workflows/$w.yml/runs?head_sha=$1&branch=$2&per_page=50" |
      jq -r '[.workflow_runs[] | select(.event == "push" or .event == "workflow_dispatch")] | sort_by(.created_at) | last
             | if . == null then "no run" else "\(.status)/\(.conclusion) \(.html_url)" end') || run="the GitHub API did not answer"
    echo "  $w: ${run:-no answer}"
    [[ "$run" = completed/success\ * ]] || rc=1
  done
  return $rc
}
