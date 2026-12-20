set -e
export CARGO_TARGET_DIR=/build/perf CARGO_PROFILE_RELEASE_DEBUG=1 CARGO_PROFILE_RELEASE_STRIP=false
cargo test -p d256-term --release --no-run 2>&1 | tail -2
bin=$(ls -t /build/perf/release/deps/pty-* | grep -v '\.d$' | head -1)
echo $bin
cd /tmp
# only the heavy test, only the yes part is of interest; the test runs yes, make-file, cat
perf record -F 499 -g --call-graph dwarf,16384 -o /tmp/perf.data $bin heavy_output --test-threads=1 --nocapture 2>&1 | tail -5
perf report -i /tmp/perf.data --no-children --percent-limit 1.5 --stdio -g none 2>/dev/null | head -60
