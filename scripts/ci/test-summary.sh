#!/bin/bash
# The last thing of a test run: which suites and tests failed, with the text of the error, from the logs of
# `cargo test --no-fail-fast`. It only prints; whether the run failed is the business of whoever ran the tests.
#   bash scripts/ci/test-summary.sh ci-logs/unit.log ci-logs/integration.log ...
echo
echo "================ summary of the test logs ================"
[ $# -gt 0 ] || echo "no logs were named"
for f in "$@"; do
  if [ ! -f "$f" ]; then echo "--- $f: no such log, that part did not run"; continue; fi
  out=$(awk '
    function reset() { delete names; delete block; delete panic; delete size; n = 0; loose = ""; cur = ""; inblock = ""; inlist = 0; last = "" }
    # what one test program left: its failed tests, each with its own text
    function flush(   i, t, from, k, lines) {
      if (n == 0 && !open) { reset(); return }
      print "  suite: " suite
      if (open) print "    DID NOT FINISH (crashed, hung or was stopped); last line about a test: " last
      for (i = 1; i <= n; i++) {
        t = names[i]; print "    FAILED " t
        if (t in block) {
          k = split(block[t], lines, "\n"); from = k > 30 ? k - 30 : 1
          for (; from <= k; from++) if (lines[from] != "") print "      " lines[from]
        } else if (t in panic) printf "%s", panic[t]
      }
      # a panic in a helper thread does not name its test; in a program that did not finish, no test is named at all
      if (open) for (t in panic) printf "%s", panic[t]
      else if (loose != "") printf "    panics in helper threads of this program:\n%s", loose
      reset()
    }
    BEGIN { suite = "(before the first test program)"; reset(); open = 0 }
    { sub(/\r$/, "") }
    /^ *(Running|Doc-tests) / { flush(); open = 0; suite = $0; sub(/^ */, "", suite); next }
    /^running [0-9]+ tests?$/ { open = 1 }
    /^test result:/ { open = 0; flush(); next }
    /SKIPPED/ { print "  SKIPPED: " $0 }
    errs > 0 { if ($0 == "") errs = 0; else { print "    " $0; errs--; next } }
    /^error(\[E[0-9]+\])?:/ { print "  " $0; errs = 12; next }
    /^---- .* stdout ----$/ { inblock = $2; cur = ""; next }
    /^failures:$/ { inblock = ""; cur = ""; inlist = 1; next }
    inblock != "" { block[inblock] = block[inblock] $0 "\n"; next }
    inlist && /^    [A-Za-z0-9_:]+$/ { if (!($1 in seen) || seen[$1] != suite) { names[++n] = $1; seen[$1] = suite } next }
    /^test / { last = $0 }
    match($0, /thread \047[^\047]*\047.*panicked at/) {
      cur = substr($0, RSTART + 8); sub(/\047.*/, "", cur)
      if (!(cur in panic)) size[cur] = 0
      panic[cur] = panic[cur] "      " substr($0, RSTART) "\n"
      if (cur ~ /^(<unnamed>$|main$|tokio-)/) loose = loose "      " substr($0, RSTART) "\n"
      next
    }
    cur != "" {
      if ($0 == "" || /^(note:|test |running |FAILED$|ok$)/ || ++size[cur] > 15) cur = ""
      else { panic[cur] = panic[cur] "      " $0 "\n"; if (cur ~ /^(<unnamed>$|main$|tokio-)/) loose = loose "      " $0 "\n" }
    }
    END { flush() }
  ' "$f")
  if [ -n "$out" ]; then printf -- '--- %s\n%s\n' "$f" "$out"; else echo "--- $f: nothing failed"; fi
done
echo "================ end of the summary ================"
