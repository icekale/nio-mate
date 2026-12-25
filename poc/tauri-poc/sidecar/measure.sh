#!/usr/bin/env bash
# measure.sh — reproduce the NIO Mate Phase 2 Chromium sidecar budget measurements.
#
# What it does (all outputs stay under /tmp/poc-sidecar and the POC evidence dir):
#   1. Installs playwright-core@1.60.0 + tsx@4.19.4 into /tmp/poc-sidecar/scratch
#   2. Downloads Playwright Chromium (Chrome for Testing + headless shell + ffmpeg)
#      into /tmp/poc-sidecar/browsers
#   3. Downloads official Node v22.24.0 darwin-arm64 for a static Node reference
#   4. Re-signs a Chromium.app copy ad-hoc (nested helpers first), plus stable
#      designated-requirement and hardened-runtime experiments
#   5. Launches Chromium via playwright-core against a local 127.0.0.1 test page
#      in headless / --headless=new / offscreen-headed modes, verifying JS +
#      canvas and measuring launch time and RSS (ps -o rss=) idle and loaded
#   6. Checks plain-Node (tsx / native) reuse of nio-login.ts and
#      mystery-box-blackbox.ts, and scans for Electron imports
#   7. Builds full and chromium-only payload zips and measures compressed size
#   8. Writes evidence/sidecar-budget.json
#
# Env overrides:
#   NIO_MATE_ROOT, POC_SIDECAR_WORK, POC_SIDECAR_EVIDENCE
#   FORCE_NPM_INSTALL=1, FORCE_BROWSER_INSTALL=1, FORCE_ZIP=1
set -euo pipefail

SIDECAR_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="${NIO_MATE_ROOT:-/Users/kale/NIO-Mate-poc}"
WORK="${POC_SIDECAR_WORK:-/tmp/poc-sidecar}"
LOGS="$WORK/logs"
SCRATCH="$WORK/scratch"
BROWSERS="$WORK/browsers"
EVIDENCE="${POC_SIDECAR_EVIDENCE:-$ROOT/poc/tauri-poc/evidence/sidecar-budget.json}"

PW_VERSION="1.60.0"
TSX_VERSION="4.19.4"
NODE_VERSION="22.24.0"
NODE_TARBALL="node-v${NODE_VERSION}-darwin-arm64.tar.gz"
NODE_URL="https://nodejs.org/dist/v${NODE_VERSION}/${NODE_TARBALL}"
NODE_SHA="3c50870c74752340f1413be9b5005f1b1d71dbbe8e1a890a9425568614a75b5b"

mkdir -p "$WORK/work" "$LOGS" "$SCRATCH" "$BROWSERS" "$WORK/downloads/official-node"

step() { echo; echo "=== $* ==="; }

step "1/8 playwright-core ${PW_VERSION} + tsx ${TSX_VERSION} in scratch"
if [ ! -d "$SCRATCH/node_modules/playwright-core" ] || [ ! -d "$SCRATCH/node_modules/tsx" ] || [ "${FORCE_NPM_INSTALL:-0}" = "1" ]; then
  cat > "$SCRATCH/package.json" <<JSON
{
  "name": "poc-sidecar-scratch",
  "private": true,
  "type": "module",
  "dependencies": {
    "playwright-core": "${PW_VERSION}",
    "tsx": "${TSX_VERSION}"
  }
}
JSON
  (cd "$SCRATCH" && npm install --no-fund --no-audit --ignore-scripts)
fi
node -e "console.log('playwright-core', require('$SCRATCH/node_modules/playwright-core/package.json').version, '| tsx', require('$SCRATCH/node_modules/tsx/package.json').version)"

step "2/8 Playwright Chromium download (PLAYWRIGHT_BROWSERS_PATH=$BROWSERS)"
if [ ! -f "$BROWSERS/chromium-1223/INSTALLATION_COMPLETE" ] || [ "${FORCE_BROWSER_INSTALL:-0}" = "1" ]; then
  (cd "$SCRATCH" && PLAYWRIGHT_BROWSERS_PATH="$BROWSERS" node node_modules/playwright-core/cli.js install chromium) 2>&1 | tee "$LOGS/playwright-install.log"
else
  echo "already installed: $BROWSERS/chromium-1223 (set FORCE_BROWSER_INSTALL=1 to re-download)"
fi

step "3/8 official Node ${NODE_VERSION} darwin-arm64 (static reference)"
OFFICIAL_BIN="$WORK/downloads/official-node/extract/node-v${NODE_VERSION}-darwin-arm64/bin/node"
if [ ! -x "$OFFICIAL_BIN" ]; then
  curl -fsSL -o "$WORK/downloads/official-node/$NODE_TARBALL" "$NODE_URL"
  echo "${NODE_SHA}  $WORK/downloads/official-node/$NODE_TARBALL" | shasum -a 256 -c -
  mkdir -p "$WORK/downloads/official-node/extract"
  tar -xzf "$WORK/downloads/official-node/$NODE_TARBALL" -C "$WORK/downloads/official-node/extract"
fi
"$OFFICIAL_BIN" --version
ls -l "$OFFICIAL_BIN"

step "4/8 codesign experiments (ad-hoc nested-first, stable requirement, hardened runtime)"
# Remove stale per-run outputs so collect.py never mixes runs.
rm -f "$LOGS"/launch-*.json "$LOGS"/launch-*.log "$LOGS"/plain-node.* "$LOGS"/resign-*.log "$LOGS"/collect.log
SRC_APP="$BROWSERS/chromium-1223/chrome-mac-arm64/Google Chrome for Testing.app"
"$SIDECAR_DIR/resign.sh" "$SRC_APP" "$WORK/work/resign-adhoc" adhoc > "$LOGS/resign-adhoc.log" 2>&1 || true
"$SIDECAR_DIR/resign.sh" "$SRC_APP" "$WORK/work/resign-stable" stable > "$LOGS/resign-stable.log" 2>&1 || true
"$SIDECAR_DIR/resign.sh" "$SRC_APP" "$WORK/work/resign-runtime" runtime > "$LOGS/resign-runtime.log" 2>&1 || true
grep -H -E "RESIGN_STATUS|VERIFY_RC|SPCTL_RC|RESIGN_FAILS" "$LOGS/resign-adhoc.log" "$LOGS/resign-stable.log" "$LOGS/resign-runtime.log" || true

step "5/8 launch + JS/canvas + RSS measurements"
EXE_ORIG="$SRC_APP/Contents/MacOS/Google Chrome for Testing"
EXE_ADHOC="$WORK/work/resign-adhoc/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"
EXE_RUNTIME="$WORK/work/resign-runtime/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"

run_launch() {
  local name="$1"; shift
  local rc=0
  echo "--- launch $name"
  node "$SIDECAR_DIR/launch-test.mjs" \
    --playwright-core "$SCRATCH/node_modules/playwright-core" \
    --browsers-path "$BROWSERS" \
    --page "$SIDECAR_DIR/test-page.html" \
    --out "$LOGS/launch-$name.json" \
    "$@" > "$LOGS/launch-$name.log" 2>&1 || rc=$?
  echo "exit=$rc"
  return 0
}

run_launch headless-default --mode headless-default
run_launch headless-full --mode headless-full --sandbox --executable "$EXE_ORIG"
run_launch headless-new --mode headless-new --sandbox --executable "$EXE_ORIG"
run_launch offscreen-headed --mode offscreen-headed --sandbox --executable "$EXE_ORIG"
run_launch offscreen-headed-gpu --mode offscreen-headed-gpu --sandbox --executable "$EXE_ORIG"
run_launch resigned-headless-full --mode headless-full --sandbox --executable "$EXE_ADHOC"
run_launch resigned-offscreen-headed --mode offscreen-headed --sandbox --executable "$EXE_ADHOC"
run_launch resign-runtime --mode headless-full --sandbox --executable "$EXE_RUNTIME"

step "6/8 plain-Node compatibility checks (tsx / native / Electron imports)"
(
  cd "$SCRATCH"
  "$SCRATCH/node_modules/.bin/tsx" "$SIDECAR_DIR/check-plain-node.mjs" \
    --scripts-root "$ROOT" \
    --scratch-dir "$SCRATCH" \
    --chromium-exe "$EXE_ORIG" \
    --page "$SIDECAR_DIR/test-page.html" \
    --out "$LOGS/plain-node.json"
) > "$LOGS/plain-node.log" 2>&1 || true
cat "$LOGS/plain-node.log"

step "7/8 compressed (zip) payload sizes"
clone_dir() { cp -cR "$1" "$2" 2>/dev/null || cp -R "$1" "$2"; }
build_zip() {
  local zip="$1" mode="$2"
  if [ -f "$zip" ] && [ "${FORCE_ZIP:-0}" != "1" ]; then
    echo "reusing $zip (set FORCE_ZIP=1 to rebuild)"
    return 0
  fi
  local stage="$WORK/work/zip-stage-$mode"
  rm -rf "$stage"
  mkdir -p "$stage/browsers"
  cp "$OFFICIAL_BIN" "$stage/node"
  clone_dir "$SCRATCH/node_modules/playwright-core" "$stage/playwright-core"
  clone_dir "$BROWSERS/chromium-1223" "$stage/browsers/chromium-1223"
  clone_dir "$BROWSERS/ffmpeg-1011" "$stage/browsers/ffmpeg-1011"
  if [ "$mode" = "full" ]; then
    clone_dir "$BROWSERS/chromium_headless_shell-1223" "$stage/browsers/chromium_headless_shell-1223"
  fi
  ditto -c -k --sequesterRsrc --keepParent "$stage" "$zip"
  rm -rf "$stage"
}
build_zip "$WORK/work/sidecar-full.zip" full
build_zip "$WORK/work/sidecar-min.zip" min
ls -lh "$WORK/work/sidecar-full.zip" "$WORK/work/sidecar-min.zip"

step "8/8 collect evidence"
python3 "$SIDECAR_DIR/collect.py" --root "$ROOT" --work "$WORK" --logs "$LOGS" --out "$EVIDENCE" | tee "$LOGS/collect.log"

echo
echo "done: $EVIDENCE"
