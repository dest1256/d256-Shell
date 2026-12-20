# Sourced by the test scripts (dev container). The container's CARGO_TARGET_DIR (/build/target) is shared with the
# Rust rewrite, whose builds would overwrite and mix with this app's: the old app gets its own build directory.
export CARGO_TARGET_DIR="${D256_TARGET_DIR:-$HOME/.cache/d256tauri-target}"
export DEVBRIDGE_BIN="$CARGO_TARGET_DIR/debug/d256shell-devbridge"
