#!/usr/bin/env python3
"""Rebuild evidence/autotest-summary.txt from the latest per-mode evidence files.

Sources (all under evidence/):
  cargo-build.log, cargo-test.log, cargo-release-build.log
  logs/<tag>.stdout.json           (one JSON line per autotest invocation, with started_ms)
  verification/logs/exit-<tag>.txt (recorded shell exit code; persist-set=137 by SIGKILL)
  logs/cookie-persist-exit-status.txt (UTC timestamps + exit codes for persistence runs)

This does not run any test; it only summarizes evidence that already exists.
Usage: scripts/summarize-evidence.py [--output evidence/autotest-summary.txt]
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EVID = os.path.join(ROOT, "evidence")
LOGS = os.path.join(EVID, "logs")
EXITS = os.path.join(EVID, "verification", "logs")

MAIN_TAGS = [
    "cookie-js-http",
    "cookie-clear",
    "cookie-rotation",
    "cookie-inject",
    "cookie-persist-set.run1",
    "cookie-persist-verify.run1",
    "cookie-persist-set.run2",
    "cookie-persist-verify.run2",
    "cookie-persist-set.run3",
    "cookie-persist-verify.run3",
    "login-capture",
    "login-lifecycle",
    "origin-http",
    "origin-http-forced-fallback",
    "origin-custom",
    "ui-commands",
    "tray",
    "nio-probe",
]
EXTRA_DELAYS = [(100, "delay100"), (500, "delay500"), (2000, "delay2000")]
RELEASE_TAGS = ["release-origin-http", "release-origin-custom", "release-cookie-js-http"]
TARGETED_TAGS = [
    ("hold-open-check", "debug"),
    ("release-hold-open-check", "release"),
    ("devtools-hook-check", "debug"),
    ("login-lifecycle-hold-open-env", "debug"),
    ("origin-http-busy-fallback", "debug"),
]


def load_json(path: str) -> dict:
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def read_exit(tag: str) -> int:
    path = os.path.join(EXITS, f"exit-{tag}.txt")
    with open(path, encoding="utf-8") as f:
        return int(f.read().strip())


def utc_from_ms(ms: float | int | None) -> str:
    if not ms:
        return "unknown"
    return dt.datetime.fromtimestamp(ms / 1000, dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def tail_line(path: str) -> str:
    with open(path, encoding="utf-8") as f:
        lines = [line.rstrip("\n") for line in f if line.strip()]
    return lines[-1].strip() if lines else "(empty)"


def cargo_finished_line(path: str) -> str:
    """Return the cargo `Finished ...` line (logs may carry trailing timing lines)."""
    with open(path, encoding="utf-8") as f:
        lines = [line.rstrip("\n").strip() for line in f if line.strip()]
    finished = [line for line in lines if line.startswith("Finished")]
    return finished[-1] if finished else (lines[-1] if lines else "(empty)")


def test_result_line(path: str) -> str:
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("test result:"):
                return line.strip()
    return "(no test result line)"


def check_counts(det: dict) -> tuple[int, int]:
    """Return (ok, total) from a mode's details.checks map (each entry has an `ok` bool)."""
    checks = det.get("checks", {}) or {}
    ok = sum(1 for v in checks.values() if isinstance(v, dict) and v.get("ok") is True)
    return ok, len(checks)


def mode_line(tag: str) -> str:
    d = load_json(os.path.join(LOGS, f"{tag}.stdout.json"))
    det = d.get("details", {}) or {}
    ok, total = check_counts(det)
    failed = det.get("failed", [])
    code = read_exit(tag)
    status = "PASS" if d.get("pass") else "FAIL"
    extra = f" status={det.get('status')}" if d.get("mode") == "nio-probe" else ""
    return (
        f"{tag:28s} {status:4s} exit={code} duration_ms={round(d.get('duration_ms', 0))} "
        f"checks={ok}/{total} failed={failed}{extra} utc={utc_from_ms(d.get('started_ms'))}"
    )


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--output", default=os.path.join(EVID, "autotest-summary.txt"))
    args = ap.parse_args()

    out: list[str] = []
    out.append("# NIO Mate Tauri POC - autotest summary")
    out.append(
        f"# Generated {dt.datetime.now(dt.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')} from the latest per-mode "
        "evidence files by scripts/summarize-evidence.py."
    )
    out.append(
        "# Not a single run-autotests.sh execution: each line is the latest recorded invocation for that tag; "
        "utc is the run's started_ms."
    )
    out.append("# Authoritative verification status: evidence/results.json and REPORT.md.")
    out.append("")
    out.append(f"cargo build: {cargo_finished_line(os.path.join(EVID, 'cargo-build.log'))}")
    out.append(f"cargo test: {test_result_line(os.path.join(EVID, 'cargo-test.log'))}")
    out.append(f"cargo build --release --features custom-protocol: {cargo_finished_line(os.path.join(EVID, 'cargo-release-build.log'))}")
    out.append("")
    out.append(f"--- harness suite invocations ({len(MAIN_TAGS)}; 13 POC_AUTOTEST modes) ---")
    for tag in MAIN_TAGS:
        out.append(mode_line(tag))
    out.append("")
    out.append(f"--- extra persistence delay pairs ({len(EXTRA_DELAYS)} pairs; set -> verify) ---")
    for delay, tag in EXTRA_DELAYS:
        set_tag = f"cookie-persist-set.{tag}"
        ver_tag = f"cookie-persist-verify.{tag}"
        s = load_json(os.path.join(LOGS, f"{set_tag}.stdout.json"))
        v = load_json(os.path.join(LOGS, f"{ver_tag}.stdout.json"))
        sd = s.get("details", {}) or {}
        vd = v.get("details", {}) or {}
        sok, sn = check_counts(sd)
        vok, vn = check_counts(vd)
        observed = round(sd.get("cookie_observed_ms_since_launch", 0))
        out.append(
            f"persist-delay-{delay:<4d}          set_exit={read_exit(set_tag)} set_pass={str(bool(s.get('pass'))).lower()} "
            f"set_checks={sok}/{sn} verify_exit={read_exit(ver_tag)} verify_pass={str(bool(v.get('pass'))).lower()} "
            f"verify_checks={vok}/{vn} verify_failed={vd.get('failed', [])} "
            f"observed_ms={observed} exit_delay_ms={delay} "
            f"utc={utc_from_ms(s.get('started_ms'))}..{utc_from_ms(v.get('started_ms'))}"
        )
    out.append("")
    out.append(f"--- release smoke ({len(RELEASE_TAGS)} runs; target/release/nio-mate-tauri-poc, is_dev=false) ---")
    for tag in RELEASE_TAGS:
        d = load_json(os.path.join(LOGS, f"{tag}.stdout.json"))
        det = d.get("details", {}) or {}
        ok, total = check_counts(det)
        status = "PASS" if d.get("pass") else "FAIL"
        out.append(
            f"{tag:28s} {status:4s} exit={read_exit(tag)} duration_ms={round(d.get('duration_ms', 0))} "
            f"checks={ok}/{total} failed={det.get('failed', [])} utc={utc_from_ms(d.get('started_ms'))}"
        )

    out.append("")
    out.append("--- round-4 targeted runs (not in run-autotests.sh; from evidence/verification/logs) ---")
    for tag, binary in TARGETED_TAGS:
        path = os.path.join(EXITS, f"{tag}.stdout.json")
        if not os.path.exists(path):
            path = os.path.join(LOGS, f"{tag}.stdout.json")
        if not os.path.exists(path):
            out.append(f"{tag:28s} MISSING ({path})")
            continue
        d = load_json(path)
        det = d.get("details", {}) or {}
        ok, total = check_counts(det)
        status = "PASS" if d.get("pass") else "FAIL"
        extra = ""
        if tag == "origin-http-busy-fallback":
            srv = det.get("server", {}) or {}
            extra = f" port={srv.get('port')} used_preferred={str(srv.get('used_preferred')).lower()}"
        out.append(
            f"{tag:28s} {status:4s} exit={read_exit(tag)} duration_ms={round(d.get('duration_ms', 0))} "
            f"checks={ok}/{total} failed={det.get('failed', [])} binary={binary}{extra} utc={utc_from_ms(d.get('started_ms'))}"
        )
    out.append("")
    out.append(
        "Note: round-4 refreshed suite rows (cookie-js-http, login-capture, login-lifecycle, ui-commands, release-*) "
        "ran on the round-4 binaries (debug 33,378,512 B / release 13,977,328 B; 35 tests); retained round-3 rows "
        "(cookie-clear, cookie-rotation, cookie-inject, cookie-persist-*, origin-http preferred/forced, origin-custom, "
        "tray, nio-probe) predate the round-4 binaries because the retained modes' code paths and core modules were "
        "unchanged (round 4 changed src/autotest.rs [new hold-open-check mode], src/login.rs [POC_HOLD_OPEN gate], "
        "src/state.rs, src/control_ui.html)."
    )

    text = "\n".join(out) + "\n"
    with open(args.output, "w", encoding="utf-8") as f:
        f.write(text)
    print(text, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
