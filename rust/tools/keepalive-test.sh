#!/usr/bin/env bash
# Keepalive test (Stage 4): opens an SSH session to the TEST container sshd-password, pauses the container (docker pause),
# waits until the session reports a lost connection (about 30 s x 4), then unpauses it and checks a new login.
# Run from the repository root:  bash rust/tools/keepalive-test.sh   (about 3 minutes). Only the test container is touched.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
c=devcontainer-sshd-password-1
dir="$root/rust/tools/.keepalive"
rm -rf "$dir"; mkdir -p "$dir"
unpause() { docker unpause "$c" >/dev/null 2>&1 || true; }
trap unpause EXIT
D256_SSH_TESTS=1 D256_KEEPALIVE_DIR=/work/rust/tools/.keepalive \
  bash "$root/rust/docker/dev.sh" cargo test -p d256-ssh --test keepalive --locked -- --nocapture > "$dir/test.log" 2>&1 &
pid=$!
for _ in $(seq 1 600); do [ -f "$dir/connected" ] && break; kill -0 $pid 2>/dev/null || break; sleep 1; done
if [ ! -f "$dir/connected" ]; then echo "the test did not connect"; tail -30 "$dir/test.log"; exit 1; fi
docker pause "$c" && date +%T > "$dir/paused" && echo "paused $c at $(cat "$dir/paused")"
for _ in $(seq 1 300); do [ -f "$dir/result" ] && break; kill -0 $pid 2>/dev/null || break; sleep 1; done
docker unpause "$c" && echo "unpaused $c"; touch "$dir/unpaused"
wait $pid; code=$?
[ -f "$dir/result" ] && echo "result: $(cat "$dir/result")"
grep -E "^test |test result|panicked" "$dir/test.log"
exit $code
