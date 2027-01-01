# Sourced by the test scripts (dev container). The container's CARGO_TARGET_DIR (/build/target) is shared with the
# Rust rewrite, whose builds would overwrite and mix with this app's: the old app gets its own build directory.
export CARGO_TARGET_DIR="${D256_TARGET_DIR:-$HOME/.cache/d256tauri-target}"
# Parallel jobs of cargo: D256_JOBS, otherwise one for every 2 GB of memory (of the container, when it is limited), at most
# one for every processor. Parallel browsers of the e2e tests: E2E_WORKERS, otherwise 3 (2 below 6 GB).
d256_mb=$(awk '/^MemTotal:/ { print int($2 / 1024) }' /proc/meminfo)
d256_limit=$(cat /sys/fs/cgroup/memory.max 2>/dev/null)
if [[ $d256_limit =~ ^[0-9]+$ ]] && ((d256_limit / 1048576 < d256_mb)); then d256_mb=$((d256_limit / 1048576)); fi
d256_jobs=$((d256_mb / 2000)); d256_cpus=$(nproc)
((d256_jobs <= d256_cpus)) || d256_jobs=$d256_cpus
((d256_jobs >= 1)) || d256_jobs=1
export CARGO_BUILD_JOBS="${D256_JOBS:-$d256_jobs}"
[ -n "${E2E_WORKERS:-}" ] || export E2E_WORKERS=$((d256_mb < 6000 ? 2 : 3))
export DEVBRIDGE_BIN="$CARGO_TARGET_DIR/debug/d256shell-devbridge"
# The build cache must be on its volume: in the container itself it is lost when the container is made again.
if [ -f /.dockerenv ] && [ "$CARGO_TARGET_DIR" = "$HOME/.cache/d256tauri-target" ] && [ -d "$CARGO_TARGET_DIR" ] &&
  { ! mountpoint -q "$CARGO_TARGET_DIR" || [ ! -w "$CARGO_TARGET_DIR" ]; }; then
  echo "WARNING: $CARGO_TARGET_DIR is not a writable volume; make the container again: docker compose -f .devcontainer/docker-compose.yml up -d dev" >&2
fi
