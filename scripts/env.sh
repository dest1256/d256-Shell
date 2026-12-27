# Sourced by the test scripts (dev container). The container's CARGO_TARGET_DIR (/build/target) is shared with the
# Rust rewrite, whose builds would overwrite and mix with this app's: the old app gets its own build directory.
export CARGO_TARGET_DIR="${D256_TARGET_DIR:-$HOME/.cache/d256tauri-target}"
export DEVBRIDGE_BIN="$CARGO_TARGET_DIR/debug/d256shell-devbridge"
# The build cache must be on its volume: in the container itself it is lost when the container is made again.
if [ -f /.dockerenv ] && [ "$CARGO_TARGET_DIR" = "$HOME/.cache/d256tauri-target" ] && [ -d "$CARGO_TARGET_DIR" ] &&
  { ! mountpoint -q "$CARGO_TARGET_DIR" || [ ! -w "$CARGO_TARGET_DIR" ]; }; then
  echo "WARNING: $CARGO_TARGET_DIR is not a writable volume; make the container again: docker compose -f .devcontainer/docker-compose.yml up -d dev" >&2
fi
