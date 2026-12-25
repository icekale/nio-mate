#!/usr/bin/env bash
# resign.sh — copy a Chromium .app and re-sign it ad-hoc (or with the repo's
# stable designated requirement / hardened runtime), signing nested helpers first.
#
# Usage:
#   resign.sh <source .app> <dest root> [adhoc|stable|runtime]
#
# Notes:
#   - Chrome for Testing as downloaded by Playwright is linker-signed/adhoc and
#     fails `codesign --verify --deep --strict` ("code has no resources but
#     signature indicates they must be present").
#   - No Developer ID is available on this machine; notarization is NOT tested.
set -u

SRC_APP="${1:?usage: resign.sh <source .app> <dest root> [adhoc|stable|runtime]}"
DEST_ROOT="${2:-/tmp/poc-sidecar/work/resign}"
MODE="${3:-adhoc}"
STABLE_IDENTIFIER="local.niomate.app"
STABLE_REQUIREMENT='=designated => identifier "local.niomate.app"'

DEST_APP="$DEST_ROOT/$(basename "$SRC_APP")"
SIGN_FLAGS=(--force --sign - --timestamp=none)
if [ "$MODE" = "runtime" ]; then
  SIGN_FLAGS+=(--options runtime)
fi

fail=0
sign_path() {
  local target="$1"
  local label="$2"
  echo "=== sign [$label] $target"
  printf 'CMD: codesign'
  printf ' %q' "${SIGN_FLAGS[@]}" "$target"
  printf '\n'
  local out rc
  out=$(/usr/bin/codesign "${SIGN_FLAGS[@]}" "$target" 2>&1); rc=$?
  [ -n "$out" ] && echo "$out"
  echo "RC=$rc"
  [ "$rc" -ne 0 ] && fail=$((fail + 1))
  return 0
}

echo "== resign.sh mode=$MODE src=$SRC_APP dest=$DEST_ROOT"
echo "== copying bundle with ditto"
rm -rf "$DEST_ROOT"
mkdir -p "$DEST_ROOT"
/usr/bin/ditto "$SRC_APP" "$DEST_APP" || { echo "COPY_FAILED"; exit 2; }

FW=$(find "$DEST_APP/Contents/Frameworks" -maxdepth 1 -type d -name "*.framework" -print -quit)
if [ -z "$FW" ]; then echo "FRAMEWORK_NOT_FOUND"; exit 2; fi
FW_VER=$(readlink "$FW/Versions/Current")
LIBS="$FW/Versions/$FW_VER/Libraries"
HELPERS="$FW/Versions/$FW_VER/Helpers"
echo "== framework=$FW"
echo "== version=$FW_VER"
echo "== helpers=$HELPERS"

echo "== 1) nested dylibs inside framework Libraries"
while IFS= read -r -d '' f; do
  sign_path "$f" "dylib"
done < <(find "$LIBS" -type f -name "*.dylib" -print0 | sort -z)

echo "== 2) loose helper Mach-O executables (not inside .app)"
while IFS= read -r -d '' f; do
  if /usr/bin/file -b "$f" | grep -q "Mach-O"; then
    sign_path "$f" "loose-helper"
  fi
done < <(find "$HELPERS" -maxdepth 1 -type f -print0 | sort -z)

echo "== 3) nested helper .app bundles"
while IFS= read -r -d '' f; do
  sign_path "$f" "helper-app"
done < <(find "$HELPERS" -maxdepth 1 -type d -name "*.app" -print0 | sort -z)

echo "== 4) framework bundle"
sign_path "$FW" "framework"

echo "== 5) main app bundle"
if [ "$MODE" = "stable" ]; then
  echo "=== sign [main-app-stable] $DEST_APP"
  out=$(/usr/bin/codesign --force --sign - --timestamp=none \
    --identifier "$STABLE_IDENTIFIER" --requirements "$STABLE_REQUIREMENT" "$DEST_APP" 2>&1); rc=$?
  [ -n "$out" ] && echo "$out"
  echo "RC=$rc"
  [ "$rc" -ne 0 ] && fail=$((fail + 1))
else
  sign_path "$DEST_APP" "main-app"
fi

echo "== verify --deep --strict"
out=$(/usr/bin/codesign --verify --deep --strict --verbose=2 "$DEST_APP" 2>&1); vrc=$?
echo "$out"
echo "VERIFY_RC=$vrc"
[ "$vrc" -ne 0 ] && fail=$((fail + 1))

echo "== signature summary (main app)"
/usr/bin/codesign -dv --verbose=4 "$DEST_APP" 2>&1 | grep -E "^(Executable|Identifier|Format|CodeDirectory|Signature|TeamIdentifier|Info.plist|Sealed Resources|Internal requirements|flags)" || true
echo "== designated requirement (main app)"
/usr/bin/codesign -d -r- "$DEST_APP" 2>&1 || true
echo "== helper signature sample"
SAMPLE_HELPER=$(find "$HELPERS" -maxdepth 1 -type d -name "*.app" -print | sort | head -1)
if [ -n "$SAMPLE_HELPER" ]; then
  /usr/bin/codesign -dv --verbose=2 "$SAMPLE_HELPER" 2>&1 | grep -E "^(Identifier|Signature|TeamIdentifier|flags)" || true
fi

echo "== spctl assessment (expected to fail without Developer ID / notarization)"
SPCTL_BIN=$(command -v spctl || echo /usr/sbin/spctl)
out=$("$SPCTL_BIN" --assess --type execute --verbose=4 "$DEST_APP" 2>&1); src=$?
echo "$out"
echo "SPCTL_RC=$src"

echo "RESIGN_APP=$DEST_APP"
echo "RESIGN_MODE=$MODE"
echo "RESIGN_FAILS=$fail"
if [ "$fail" -eq 0 ]; then
  echo "RESIGN_STATUS=ok"
  exit 0
else
  echo "RESIGN_STATUS=fail"
  exit 1
fi
