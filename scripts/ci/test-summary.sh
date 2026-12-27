#!/bin/bash
# The last thing of a test run: which suites and tests failed, with the text of the error, from the logs of
# `cargo test --no-fail-fast`. It only prints; whether the run failed is the business of whoever ran the tests.
# In a GitHub Actions step (GITHUB_ACTIONS set) each failed test is an annotation too, which the public page of the run
# shows without signing in: so passwords and file paths are taken out of everything this script prints.
#   bash scripts/ci/test-summary.sh ci-logs/unit.log ci-logs/integration.log ...

# passwords of the test servers (test-server/entrypoint.sh) and of the Windows test user
redact() {
  local text=$1 secret
  for secret in "${D256_WIN_SSH_PASS:-}" "${D256_WIN_SSH_KEY:-}" testpass innerpass rootpass otherpass keypass JBSWY3DPEHPK3PXP; do
    [ -n "$secret" ] && text=${text//"$secret"/***}
  done
  printf '%s\n' "$text" | LC_ALL=C sed -E \
    -e '/BEGIN [A-Z ]*PRIVATE KEY/,/END [A-Z ]*PRIVATE KEY/c\      <private key>' \
    -e 's#(^|[^A-Za-z0-9_])(\\\\[?.]\\+)?[A-Za-z]:(\\+|/)([^]\\/"'"'"'<>|:*?]+\\+|[^]\\/"'"'"' <>|:*?]+/)*[^]\\/"'"'"' ,;:)<>|*?]*#\1<path>#g' \
    -e 's#(^|[^A-Za-z0-9_.<-])/(home|root|tmp|var|run|etc|opt|usr|testkeys|sshlogs|workspaces|ci-build|github|__w|Users)(/[^ "'"'"',;:()<>]*)?#\1<path>#g' \
    -e 's#(id_(ed25519|rsa|ecdsa|enc|other|putty)[A-Za-z0-9_.]*|d256test_key[A-Za-z0-9_.]*)#<key>#g'
}

# the text of a workflow command: GitHub reads these three characters only when they are written like this
encode() { local t=${1//%/%25}; t=${t//$'\r'/%0D}; printf '%s' "${t//$'\n'/%0A}"; }

annotations=0
# annotate <title> <text>; GitHub shows at most 10 errors of a step
annotate() {
  [ -n "${GITHUB_ACTIONS:-}" ] && [ -n "$1" ] || return 0
  annotations=$((annotations + 1))
  [ $annotations -le 10 ] || return 0
  local title text=$2
  [ ${#text} -le 3500 ] || text="${text:0:1200}"$'\n...\n'"${text: -2200}"
  [ $annotations -lt 10 ] || { set -- "more failures" ""; text="More failed than GitHub shows: see the log of the step."; }
  title=$(encode "$1"); title=${title//:/%3A}; title=${title//,/%2C}
  echo "::error title=$title::$(encode "$text")"
}

# one annotation for every failed test, unfinished program and compile error of the summary of a log
annotate_log() {
  local log=$1 line suite="" title="" text=""
  while IFS= read -r line; do
    case $line in
      "  suite: "*) annotate "$title" "$text"; title=""; suite=${line#  suite: } ;;
      "    FAILED "*) annotate "$title" "$text"; title="$log: ${line#    FAILED }"; text="$suite" ;;
      "    DID NOT FINISH"*) annotate "$title" "$text"; title="$log: did not finish"; text="$suite"$'\n'"$line" ;;
      "  error: test failed"*|"  error: "*"target"*"failed:"*) annotate "$title" "$text"; title="" ;;
      "  error"*) annotate "$title" "$text"; title="$log: error"; text="$line" ;;
      "  KNOWN-HANG "*) [ -z "${GITHUB_ACTIONS:-}" ] || echo "::warning title=known limitation::$(encode "${line#  KNOWN-HANG }")" ;;
      *) [ -z "$title" ] || text+=$'\n'"$line" ;;
    esac
  done <<< "$2"
  annotate "$title" "$text"
}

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
    match($0, /KNOWN-HANG .*/) { print "  " substr($0, RSTART); next }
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
  if [ -z "$out" ]; then echo "--- $f: nothing failed"; continue; fi
  out=$(redact "$out")
  printf -- '--- %s\n%s\n' "$f" "$out"
  annotate_log "$(basename "$f" .log)" "$out"
done
echo "================ end of the summary ================"
