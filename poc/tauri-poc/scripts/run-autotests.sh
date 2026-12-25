#!/bin/bash
# Build (debug), run unit tests, and run every synthetic autotest mode, saving logs to evidence/.
#
# Usage:  scripts/run-autotests.sh
# Env:
#   POC_SKIP_BUILD=1        skip `cargo build`
#   POC_SKIP_NIO_PROBE=1    skip the live https://www.nio.cn/ probe (network-dependent)
#   POC_SKIP_TRAY=1         skip the tray/panel autotest (requires a GUI session)
#   POC_FORCE_PORT_FALLBACK=1  force the random fallback port for the whole run
set -u
cd "$(dirname "$0")/.." || exit 1
ROOT="$(pwd)"
BIN="${POC_BIN:-$ROOT/target/debug/nio-mate-tauri-poc}"
EVID="$ROOT/evidence"
LOGS="$EVID/logs"
SUMMARY="$EVID/autotest-summary.txt"
mkdir -p "$EVID" "$LOGS"
: > "$SUMMARY"

if [ "${POC_SKIP_BUILD:-0}" != "1" ]; then
  echo "=== cargo build (log: evidence/cargo-build.log)"
  cargo build > "$EVID/cargo-build.log" 2>&1
  echo "cargo build exit=$?" | tee -a "$SUMMARY"
fi

echo "=== cargo test (log: evidence/cargo-test.log)"
cargo test > "$EVID/cargo-test.log" 2>&1
TEST_EXIT=$?
echo "cargo test exit=$TEST_EXIT" | tee -a "$SUMMARY"
grep -E "^test result:" "$EVID/cargo-test.log" | tee -a "$SUMMARY"

summarize() {
  local tag="$1"
  local code="$2"
  local out="$LOGS/$tag.stdout.json"
  python3 - "$out" "$tag" "$code" >> "$SUMMARY" <<'PY'
import json, sys
out, tag, code = sys.argv[1], sys.argv[2], sys.argv[3]
try:
    d = json.load(open(out))
except Exception as e:
    print(f"{tag:28s} NO-JSON exit={code} err={e}")
    sys.exit(0)
det = d.get("details", {})
failed = det.get("failed")
extra = ""
if failed is not None:
    extra = f" failed={failed}"
elif det.get("harness_error"):
    extra = f" harness_error={det.get('harness_error')}"
status = "PASS" if d.get("pass") else "FAIL"
print(f"{tag:28s} {status:4s} exit={code} duration_ms={round(d.get('duration_ms', 0))}{extra}")
PY
}

run_mode() {
  local mode="$1" tag="$2"; shift 2
  echo "--- $tag (POC_AUTOTEST=$mode $*)"
  env POC_AUTOTEST="$mode" POC_EVIDENCE_DIR="$EVID" "$@" "$BIN" > "$LOGS/$tag.stdout.json" 2> "$LOGS/$tag.stderr.log"
  local code=$?
  mkdir -p "$EVID/verification/logs"
  printf '%s\n' "$code" > "$EVID/verification/logs/exit-$tag.txt"
  summarize "$tag" "$code"
}

# --- Cookie / data-store suite -------------------------------------------------------------
run_mode cookie-js-http cookie-js-http
run_mode cookie-clear cookie-clear
run_mode cookie-rotation cookie-rotation
run_mode cookie-inject cookie-inject

# Persistence across immediate SIGKILL: set (process 1 self-SIGKILLs, exit 137) -> verify (process 2), 3x
for i in 1 2 3; do
  delay=0
  [ "$i" = "3" ] && delay=200
  echo "--- cookie-persist run $i (exit delay ${delay} ms)"
  env POC_AUTOTEST=cookie-persist-set POC_EVIDENCE_DIR="$EVID" POC_PERSIST_EXIT_DELAY_MS="$delay" "$BIN" \
    > "$LOGS/cookie-persist-set.run$i.stdout.json" 2> "$LOGS/cookie-persist-set.run$i.stderr.log"
  set_code=$?
  cp "$EVID/cookie-persist-set.json" "$LOGS/cookie-persist-set.run$i.json" 2>/dev/null
  printf '%s\n' "$set_code" > "$EVID/verification/logs/exit-cookie-persist-set.run$i.txt"
  sleep 1
  env POC_AUTOTEST=cookie-persist-verify POC_EVIDENCE_DIR="$EVID" "$BIN" \
    > "$LOGS/cookie-persist-verify.run$i.stdout.json" 2> "$LOGS/cookie-persist-verify.run$i.stderr.log"
  ver_code=$?
  cp "$EVID/cookie-persist-verify.json" "$LOGS/cookie-persist-verify.run$i.json" 2>/dev/null
  printf '%s\n' "$ver_code" > "$EVID/verification/logs/exit-cookie-persist-verify.run$i.txt"
  summarize "cookie-persist-set.run$i" "$set_code"
  summarize "cookie-persist-verify.run$i" "$ver_code"
done

# --- Login window capture / lifecycle ------------------------------------------------------
run_mode login-capture login-capture
run_mode login-lifecycle login-lifecycle

# --- Origin / IPC --------------------------------------------------------------------------
run_mode origin-http origin-http
run_mode origin-http origin-http-forced-fallback POC_FORCE_PORT_FALLBACK=1
run_mode origin-custom origin-custom
run_mode ui-commands ui-commands

# --- Tray icon + panel (requires an Aqua GUI session; skip with POC_SKIP_TRAY=1) -----------
if [ "${POC_SKIP_TRAY:-0}" != "1" ]; then
  run_mode tray tray POC_TRAY_SCREENSHOT="$EVID/tray-panel-autotest.png"
else
  echo "tray skipped (POC_SKIP_TRAY=1)" >> "$SUMMARY"
fi

# --- Live site probe (network dependent; exits 1 with status BLOCKED/HTTP_ERROR if unreachable)
if [ "${POC_SKIP_NIO_PROBE:-0}" != "1" ]; then
  run_mode nio-probe nio-probe
else
  echo "nio-probe skipped (POC_SKIP_NIO_PROBE=1)" >> "$SUMMARY"
fi

echo
echo "=== Summary ($SUMMARY)"
cat "$SUMMARY"
