# Sourced by the check scripts: npm packages and the built UI, and what a check left behind in git.
# npm ci (never `npm install`, which edits the lock file), only when the packages are not those of this lock file:
# node_modules of ui/ is a volume that outlives the clone.
npm_deps() {
  local want
  want="$(sha256sum <"$1/package-lock.json") $(node -v) $(uname -m)"
  [ "$(cat "$1/node_modules/.d256-lock" 2>/dev/null)" = "$want" ] && return 0
  (cd "$1" && npm ci --silent --no-audit) && echo "$want" >"$1/node_modules/.d256-lock"
}

ui_build() { npm_deps ui && (cd ui && npm run build); }

# safe.directory: on a folder of Windows the files belong to another user
git_state() { git -c safe.directory='*' status --porcelain 2>&1; }

git_unchanged() {
  local now
  now=$(git_state)
  [ "$now" = "$1" ] && return 0
  echo "ERROR: the check changed files that git sees:"
  diff <(echo "$1") <(echo "$now") | grep '^[<>]'
  return 1
}
