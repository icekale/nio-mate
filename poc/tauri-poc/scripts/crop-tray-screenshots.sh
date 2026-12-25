#!/bin/bash
# Reproduce the tray/panel crop images from the full-screen screencapture outputs.
#
# The full-screen captures are 3440x1440 (the recorded display). The crops were
# measured against the captures by exact pixel match and use only macOS's
# built-in `sips` (no extra dependency):
#
#   evidence/tray-panel.png          -> evidence/tray-panel-crop.png
#       crop 520x540 at offset (y=0, x=2350)  (panel bounds 2452,36 342x470 in that capture)
#   evidence/tray-menu.png           -> evidence/tray-menu-crop.png
#       crop 520x420 at offset (y=0, x=2350)
#   evidence/tray-panel-autotest.png -> evidence/verification/tray-panel-autotest-crop.png
#       crop 520x540 at offset (y=0, x=2451)  (panel bounds 2541,36 342x470 in the current capture)
#
# Usage: scripts/crop-tray-screenshots.sh
# Env:   POC_EVIDENCE_DIR  override evidence dir (default: <repo>/evidence)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
EVID="${POC_EVIDENCE_DIR:-$ROOT/evidence}"

command -v sips >/dev/null 2>&1 || { echo "sips not found (macOS required)" >&2; exit 1; }

crop() {
  local src="$1" out="$2" height="$3" width="$4" offset_y="$5" offset_x="$6"
  if [ ! -f "$src" ]; then
    echo "missing source capture: $src" >&2
    return 1
  fi
  mkdir -p "$(dirname "$out")"
  sips -c "$height" "$width" --cropOffset "$offset_y" "$offset_x" "$src" --out "$out" >/dev/null
  echo "cropped $out (${width}x${height} at y=${offset_y}, x=${offset_x} from $(basename "$src"))"
}

crop "$EVID/tray-panel.png" "$EVID/tray-panel-crop.png" 540 520 0 2350
crop "$EVID/tray-menu.png" "$EVID/tray-menu-crop.png" 420 520 0 2350
crop "$EVID/tray-panel-autotest.png" "$EVID/verification/tray-panel-autotest-crop.png" 540 520 0 2451
