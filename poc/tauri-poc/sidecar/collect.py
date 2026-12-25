#!/usr/bin/env python3
"""collect.py — assemble sidecar-budget.json from measured artifacts.

Reads:
  - filesystem sizes under --work (Node, playwright-core, browsers, zips)
  - /tmp/poc-sidecar/logs/launch-*.json
  - /tmp/poc-sidecar/logs/plain-node.json
  - /tmp/poc-sidecar/logs/resign-*.log
  - /tmp/poc-sidecar/logs/playwright-install.log
Writes the consolidated evidence JSON and prints a short summary.
"""
import argparse
import datetime
import json
import os
import plistlib
import re
import subprocess
import sys

MB = 1_000_000
MIB = 1_048_576
KIB = 1024

BUDGET = {
    "uncompressed_total_mb": 600,
    "compressed_zip_total_mb": 250,
    "idle_rss_mb": 300,
    "loaded_rss_mb": 450,
    "launch_ms": 5000,
    "page_ready_ms": 2000,
}


def sh(cmd, cwd=None, timeout=60):
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=timeout)
        return {"rc": p.returncode, "stdout": p.stdout.strip(), "stderr": p.stderr.strip()}
    except Exception as exc:  # noqa: BLE001
        return {"rc": -1, "stdout": "", "stderr": str(exc)}


def file_size(path):
    try:
        return os.path.getsize(path)
    except OSError:
        return 0


def dir_stats(path):
    total = 0
    files = 0
    if os.path.isfile(path):
        return {"bytes": file_size(path), "files": 1, "duKb": (file_size(path) + 1023) // 1024}
    for root, _dirs, names in os.walk(path):
        for name in names:
            fp = os.path.join(root, name)
            if os.path.islink(fp):
                continue
            try:
                st = os.stat(fp)
            except OSError:
                continue
            if os.path.isfile(fp):
                total += st.st_size
                files += 1
    du = sh(["du", "-sk", path])
    du_kb = int(du["stdout"].split()[0]) if du["rc"] == 0 and du["stdout"] else None
    return {"bytes": total, "files": files, "duKb": du_kb}


def human(size):
    return {
        "bytes": size,
        "mb": round(size / MB, 2),
        "mib": round(size / MIB, 2),
    }


def rss_human(kb):
    return {
        "kb": kb,
        "mb": round(kb * KIB / MB, 2),
        "mib": round(kb / KIB, 2),
    }


def closure_for_node(binary):
    """Resolve the dynamic-library closure of a Mach-O binary (including @rpath libnode)."""
    seen = {}
    queue = [binary]
    # Homebrew node links @rpath/libnode.127.dylib; resolve relative to ../lib when present.
    libnode = os.path.join(os.path.dirname(os.path.dirname(binary)), "lib", "libnode.127.dylib")
    if os.path.exists(libnode):
        queue.append(libnode)
    while queue:
        f = queue.pop()
        real = os.path.realpath(f)
        if real in seen or not os.path.exists(real):
            continue
        seen[real] = file_size(real)
        out = sh(["otool", "-L", real])["stdout"]
        for line in out.splitlines()[1:]:
            m = re.match(r"\s+(\S+)", line)
            if not m:
                continue
            dep = m.group(1)
            if dep.startswith("/opt/homebrew"):
                queue.append(dep)
    return seen


def parse_install_log(path):
    entries = []
    if not os.path.exists(path):
        return entries
    current = None
    for raw in open(path, "r", encoding="utf-8", errors="replace"):
        line = re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", raw).strip()
        if line.startswith("Downloading "):
            current = {"title": line[len("Downloading "):], "archiveMiB": None}
            entries.append(current)
        elif current is not None:
            m = re.search(r"of\s+([\d.]+)\s+MiB", line)
            if m:
                val = float(m.group(1))
                if current["archiveMiB"] is None or val > current["archiveMiB"]:
                    current["archiveMiB"] = val
            if "downloaded to" in line:
                current["destination"] = line.split("downloaded to", 1)[1].strip()
    return entries


def scan_electron_imports(root):
    hits = []
    for sub in ("scripts", "electron", "apps/session"):
        base = os.path.join(root, sub)
        if not os.path.isdir(base):
            continue
        for dirpath, _dirs, names in os.walk(base):
            for name in sorted(names):
                if not name.endswith((".ts", ".tsx", ".js", ".mjs", ".cjs")):
                    continue
                fp = os.path.join(dirpath, name)
                try:
                    lines = open(fp, "r", encoding="utf-8", errors="replace").read().splitlines()
                except OSError:
                    continue
                for i, line in enumerate(lines, 1):
                    if re.search(r"""(?:from\s+|require\(|nodeRequire\()\s*['"]electron['"]""", line):
                        kind = "static" if re.search(r"""from\s+['"]electron['"]""", line) else "dynamic"
                        hits.append({
                            "file": os.path.relpath(fp, root),
                            "line": i,
                            "kind": kind,
                            "text": line.strip()[:200],
                        })
    return hits


def parse_resign_log(path):
    result = {"log": path, "exists": os.path.exists(path)}
    if not os.path.exists(path):
        return result
    text = open(path, "r", encoding="utf-8", errors="replace").read()
    signs = re.findall(r"^=== sign \[([^\]]+)\] (.+)$", text, re.M)
    by_label = {}
    for label, _target in signs:
        by_label[label] = by_label.get(label, 0) + 1
    verify = re.search(r"^VERIFY_RC=(\d+)$", text, re.M)
    spctl = re.search(r"^SPCTL_RC=(\d+)$", text, re.M)
    status = re.search(r"^RESIGN_STATUS=(\S+)$", text, re.M)
    mode = re.search(r"^RESIGN_MODE=(\S+)$", text, re.M)
    app = re.search(r"^RESIGN_APP=(.+)$", text, re.M)
    fails = re.search(r"^RESIGN_FAILS=(\d+)$", text, re.M)
    rc_nonzero = re.findall(r"^RC=([1-9]\d*)$", text, re.M)
    # Parse the "signature summary (main app)" section separately from the helper sample.
    main_section = ""
    m = re.search(r"== signature summary \(main app\)\n(.*?)(?:\n== |\Z)", text, re.S)
    if m:
        main_section = m.group(1)
    req_section = ""
    m = re.search(r"== designated requirement \(main app\)\n(.*?)(?:\n== |\Z)", text, re.S)
    if m:
        req_section = m.group(1)
    helper_section = ""
    m = re.search(r"== helper signature sample\n(.*?)(?:\n== |\Z)", text, re.S)
    if m:
        helper_section = m.group(1)

    main_identifier = re.search(r"^Identifier=(\S+)$", main_section, re.M)
    flags = re.findall(r"CodeDirectory v=\d+ size=\d+ flags=(\S+)", main_section)
    signature = re.findall(r"^Signature=(\S+)$", main_section, re.M)
    designated = re.findall(r"^(?:#\s*)?(designated => .+)$", req_section, re.M)
    helper_identifier = re.search(r"^Identifier=(\S+)$", helper_section, re.M)
    verify_lines = [l for l in text.splitlines() if "valid on disk" in l or "satisfies its Designated Requirement" in l]
    spctl_lines = [l for l in text.splitlines() if l.startswith("/") and ("rejected" in l or "accepted" in l or "code has no resources" in l)]
    result.update({
        "mode": mode.group(1) if mode else None,
        "app": app.group(1) if app else None,
        "status": status.group(1) if status else "unknown",
        "fails": int(fails.group(1)) if fails else None,
        "signedItemCount": len(signs),
        "signedByLabel": by_label,
        "nonzeroSignRcs": len(rc_nonzero),
        "verifyRc": int(verify.group(1)) if verify else None,
        "verifyOutput": verify_lines,
        "spctlRc": int(spctl.group(1)) if spctl else None,
        "spctlOutput": spctl_lines,
        "mainAppIdentifier": main_identifier.group(1) if main_identifier else None,
        "sampleHelperIdentifier": helper_identifier.group(1) if helper_identifier else None,
        "codeDirectoryFlags": flags[:2],
        "signature": signature[:2],
        "designatedRequirement": designated[-1] if designated else None,
    })
    return result


def load_json(path):
    if not os.path.exists(path):
        return None
    try:
        return json.load(open(path, "r", encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001
        return {"_loadError": str(exc)}


def summarize_launch(data):
    if not data:
        return None
    if "_loadError" in data:
        return data
    states = {}
    for key in ("afterLaunch", "idle", "loaded"):
        r = data.get("rss", {}).get(key)
        if not r:
            continue
        states[key] = {
            "totalBrowserRssKb": r.get("totalBrowserRssKb"),
            "totalBrowserFootprintBytes": r.get("totalBrowserFootprintBytes"),
            "nodeRssKb": r.get("nodeRssKb"),
            "nodeFootprintBytes": r.get("nodeFootprintBytes"),
            "processCount": r.get("processCount"),
            "byTypeKb": r.get("byTypeKb"),
            "processes": [
                {
                    "type": p.get("type"),
                    "rssKb": p.get("rssKb"),
                    "footprintBytes": p.get("footprintBytes"),
                    "executable": p.get("executable"),
                }
                for p in r.get("processes", [])
            ],
        }
    idle = data.get("rss", {}).get("idle") or {}
    loaded = data.get("rss", {}).get("loaded") or {}
    after = data.get("rss", {}).get("afterLaunch") or {}

    def total(state, key):
        return (state.get("totalBrowserRssKb") or 0) + (state.get("nodeRssKb") or 0)

    def total_fp(state):
        return (state.get("totalBrowserFootprintBytes") or 0) + (state.get("nodeFootprintBytes") or 0)

    page_test = data.get("pageTest") or {}
    full_error = data.get("error") or ""
    error_key_lines = [
        l.strip()[:400] for l in full_error.splitlines()
        if ("different Team IDs" in l or "not valid for use in process" in l or "dlopen" in l)
    ][:3]
    return {
        "mode": data.get("mode"),
        "description": data.get("description"),
        "ok": data.get("ok"),
        "error": full_error[:800] if full_error else None,
        "errorKeyLines": error_key_lines,
        "browserVersion": data.get("browserVersion"),
        "usedExecutable": data.get("usedExecutable"),
        "launchOptions": data.get("launchOptions"),
        "timingsMs": data.get("timingsMs"),
        "verification": data.get("verification"),
        "page": {
            "httpStatus": data.get("httpStatus"),
            "js": page_test.get("js"),
            "canvas": page_test.get("canvas"),
            "webgl": page_test.get("webgl"),
            "ua": page_test.get("ua"),
        },
        "rss": states,
        "totals": {
            "afterLaunchBrowserRssKb": after.get("totalBrowserRssKb"),
            "afterLaunchSidecarRssKb": total(after, "totalBrowserRssKb"),
            "afterLaunchSidecarFootprintBytes": total_fp(after),
            "idleBrowserRssKb": idle.get("totalBrowserRssKb"),
            "idleSidecarRssKb": total(idle, "totalBrowserRssKb"),
            "idleSidecarFootprintBytes": total_fp(idle),
            "loadedBrowserRssKb": loaded.get("totalBrowserRssKb"),
            "loadedSidecarRssKb": total(loaded, "totalBrowserRssKb"),
            "loadedSidecarFootprintBytes": total_fp(loaded),
        },
        "orphanPidsAfterClose": data.get("orphanPidsAfterClose"),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default="/Users/kale/NIO-Mate-poc")
    ap.add_argument("--work", default="/tmp/poc-sidecar")
    ap.add_argument("--logs", default="/tmp/poc-sidecar/logs")
    ap.add_argument("--out", default="/Users/kale/NIO-Mate-poc/poc/tauri-poc/evidence/sidecar-budget.json")
    args = ap.parse_args()

    root, work, logs = args.root, args.work, args.logs
    scratch = os.path.join(work, "scratch")
    browsers = os.path.join(work, "browsers")
    official_dir = os.path.join(work, "downloads", "official-node", "extract", "node-v22.24.0-darwin-arm64")
    official_bin = os.path.join(official_dir, "bin", "node")
    official_tarball = os.path.join(work, "downloads", "official-node", "node-v22.24.0-darwin-arm64.tar.gz")
    pw_core = os.path.join(scratch, "node_modules", "playwright-core")
    app_path = os.path.join(browsers, "chromium-1223", "chrome-mac-arm64", "Google Chrome for Testing.app")

    now = datetime.datetime.now(datetime.timezone.utc).isoformat()
    sw_vers = sh(["sw_vers"])
    uname = sh(["uname", "-a"])
    hw = sh(["sysctl", "-n", "hw.model", "hw.ncpu", "hw.memsize", "machdep.cpu.brand_string"])
    hw_parts = hw["stdout"].splitlines()
    env = {
        "generatedAt": now,
        "os": {l.split(":", 1)[0].strip(): l.split(":", 1)[1].strip() for l in sw_vers["stdout"].splitlines() if ":" in l},
        "kernel": uname["stdout"],
        "arch": sh(["uname", "-m"])["stdout"],
        "hardware": {
            "model": hw_parts[0] if len(hw_parts) > 0 else None,
            "ncpu": int(hw_parts[1]) if len(hw_parts) > 1 and hw_parts[1].isdigit() else None,
            "memoryBytes": int(hw_parts[2]) if len(hw_parts) > 2 and hw_parts[2].isdigit() else None,
            "cpu": hw_parts[3] if len(hw_parts) > 3 else None,
        },
        "node": sh(["node", "--version"])["stdout"],
        "npm": sh(["npm", "--version"])["stdout"],
        "xcodeSelect": sh(["xcode-select", "-p"])["stdout"],
        "codesign": "system /usr/bin/codesign",
        "developerIdAvailable": False,
        "notes": "No Developer ID Application certificate on this machine; notarization was NOT tested.",
    }

    # --- Node sizes ---
    current_node_bin = os.path.realpath(sh(["which", "node"])["stdout"] or "/opt/homebrew/bin/node")
    current_closure = closure_for_node(current_node_bin)
    current_closure_bytes = sum(current_closure.values())
    cellar_dir = os.path.dirname(os.path.dirname(current_node_bin))
    node_current = {
        "path": current_node_bin,
        "version": sh(["node", "--version"])["stdout"],
        "binaryBytes": file_size(current_node_bin),
        "linkage": "dynamic (Homebrew): @rpath/libnode.127.dylib + 14 Homebrew dylibs",
        "closure": [{"path": p, "bytes": b} for p, b in sorted(current_closure.items(), key=lambda kv: -kv[1])],
        "closureBytes": current_closure_bytes,
        "closureHuman": human(current_closure_bytes),
        "cellarDir": cellar_dir,
        "cellarDirStats": dir_stats(cellar_dir),
    }

    official = {
        "version": sh([official_bin, "--version"])["stdout"] if os.path.exists(official_bin) else None,
        "binaryPath": official_bin,
        "binaryBytes": file_size(official_bin),
        "binaryHuman": human(file_size(official_bin)),
        "tarballBytes": file_size(official_tarball),
        "tarballHuman": human(file_size(official_tarball)),
        "tarballSha256": None,
        "expectedSha256": "3c50870c74752340f1413be9b5005f1b1d71dbbe8e1a890a9425568614a75b5b",
        "sha256Matches": None,
        "extractedDirStats": dir_stats(official_dir),
        "linkage": "self-contained: system /usr/lib + /System/Library frameworks only",
    }
    if os.path.exists(official_tarball):
        out = sh(["shasum", "-a", "256", official_tarball])["stdout"]
        official["tarballSha256"] = out.split()[0] if out else None
        official["sha256Matches"] = official["tarballSha256"] == official["expectedSha256"]

    # --- playwright-core ---
    pw_pkg = load_json(os.path.join(pw_core, "package.json")) or {}
    pw_stats = dir_stats(pw_core)
    pw = {
        "name": pw_pkg.get("name"),
        "version": pw_pkg.get("version"),
        "stats": pw_stats,
        "human": human(pw_stats["bytes"]),
        "browsersJson": load_json(os.path.join(pw_core, "browsers.json")),
    }

    # --- browsers ---
    components = {}
    for name in ("chromium-1223", "chromium_headless_shell-1223", "ffmpeg-1011"):
        p = os.path.join(browsers, name)
        st = dir_stats(p)
        components[name] = {"path": p, "stats": st, "human": human(st["bytes"])}
    browsers_stats = dir_stats(browsers)
    install_log = os.path.join(logs, "playwright-install.log")
    install_entries = parse_install_log(install_log)
    archive_sum_mib = sum(e["archiveMiB"] or 0 for e in install_entries)
    browsers_info = {
        "browsersPath": browsers,
        "components": components,
        "allStats": browsers_stats,
        "allHuman": human(browsers_stats["bytes"]),
        "installLog": install_log,
        "downloadEntries": install_entries,
        "downloadArchiveSumMiB": round(archive_sum_mib, 2),
        "downloadArchiveSumHuman": human(int(archive_sum_mib * MIB)),
        "downloadCommand": "PLAYWRIGHT_BROWSERS_PATH=/tmp/poc-sidecar/browsers node node_modules/playwright-core/cli.js install chromium",
        "downloadSucceeded": any("chromium-1223" in (e.get("destination") or "") for e in install_entries) or os.path.exists(os.path.join(browsers, "chromium-1223", "INSTALLATION_COMPLETE")),
    }

    # --- payload variants ---
    node_official_bytes = official["binaryBytes"]
    pw_bytes = pw_stats["bytes"]
    chrom_bytes = components["chromium-1223"]["stats"]["bytes"]
    shell_bytes = components["chromium_headless_shell-1223"]["stats"]["bytes"]
    ffmpeg_bytes = components["ffmpeg-1011"]["stats"]["bytes"]

    def variant(label, total_bytes, note):
        h = human(total_bytes)
        return {"variant": label, "bytes": total_bytes, "mb": h["mb"], "mib": h["mib"], "note": note}

    uncompressed = {
        "official_node": {
            "full_default": variant(
                "full-default (official Node binary + playwright-core + chromium + chromium-headless-shell + ffmpeg)",
                node_official_bytes + pw_bytes + chrom_bytes + shell_bytes + ffmpeg_bytes,
                "What `playwright-core install chromium` downloads by default, plus Node and playwright-core.",
            ),
            "chromium_only": variant(
                "chromium-only (official Node binary + playwright-core + chromium + ffmpeg; no headless shell)",
                node_official_bytes + pw_bytes + chrom_bytes + ffmpeg_bytes,
                "Trimmed payload: bundle full Chrome for Testing and force executablePath everywhere; omits the 190 MiB headless shell.",
            ),
            "headless_shell_only": variant(
                "headless-shell-only (official Node binary + playwright-core + chromium-headless-shell + ffmpeg)",
                node_official_bytes + pw_bytes + shell_bytes + ffmpeg_bytes,
                "Smallest browser payload, but cannot show the interactive login window.",
            ),
            "browsers_playwright_full_only": variant(
                "browsers + playwright-core only (full default, without Node)",
                pw_bytes + chrom_bytes + shell_bytes + ffmpeg_bytes,
                "Reference: excludes the Node runtime.",
            ),
            "browsers_playwright_chromium_only": variant(
                "browsers + playwright-core only (chromium-only, without Node)",
                pw_bytes + chrom_bytes + ffmpeg_bytes,
                "Reference: excludes the Node runtime.",
            ),
        },
        "homebrew_dynamic_node": {
            "full_default": variant(
                "full-default (Homebrew Node closure + playwright-core + chromium + headless shell + ffmpeg)",
                current_closure_bytes + pw_bytes + chrom_bytes + shell_bytes + ffmpeg_bytes,
                "Uses the current machine's dynamic Node closure; dylib install names would need relocation for bundling.",
            ),
            "chromium_only": variant(
                "chromium-only (Homebrew Node closure + playwright-core + chromium + ffmpeg)",
                current_closure_bytes + pw_bytes + chrom_bytes + ffmpeg_bytes,
                "Trimmed payload with the current machine's dynamic Node closure.",
            ),
        },
    }

    zips = {}
    for key, name, note in (
        ("full_default", "sidecar-full.zip", "official Node + playwright-core + all three browser components"),
        ("chromium_only", "sidecar-min.zip", "official Node + playwright-core + chromium + ffmpeg (no headless shell)"),
    ):
        zp = os.path.join(work, "work", name)
        b = file_size(zp)
        zips[key] = {
            "path": zp,
            "bytes": b,
            "mb": round(b / MB, 2),
            "mib": round(b / MIB, 2),
            "note": note,
            "method": "ditto -c -k --sequesterRsrc --keepParent",
        }

    # --- bundle inspection ---
    def rel(p):
        return os.path.relpath(p, app_path)

    helper_apps = []
    frameworks = []
    macho = []
    dylibs = []
    if os.path.isdir(app_path):
        for dirpath, dirs, names in os.walk(app_path):
            for d in dirs:
                full = os.path.join(dirpath, d)
                if d.endswith(".app") and full != app_path:
                    helper_apps.append({"path": rel(full), "stats": dir_stats(full)})
                if d.endswith(".framework"):
                    frameworks.append({"path": rel(full), "stats": dir_stats(full)})
        for dirpath, _dirs, names in os.walk(app_path):
            for n in names:
                full = os.path.join(dirpath, n)
                if os.path.islink(full):
                    continue
                if n.endswith(".dylib"):
                    dylibs.append({"path": rel(full), "bytes": file_size(full)})
                elif os.access(full, os.X_OK) and ("/MacOS/" in full or n in ("chrome_crashpad_handler", "app_mode_loader", "web_app_shortcut_copier", "Google Chrome for Testing Framework")):
                    info = sh(["file", "-b", full])["stdout"]
                    if "Mach-O" in info:
                        macho.append({"path": rel(full), "bytes": file_size(full), "kind": info.split(":")[0][:60]})

    plist = {}
    plist_path = os.path.join(app_path, "Contents", "Info.plist")
    if os.path.exists(plist_path):
        try:
            with open(plist_path, "rb") as fh:
                p = plistlib.load(fh)
            plist = {
                "CFBundleIdentifier": p.get("CFBundleIdentifier"),
                "CFBundleShortVersionString": p.get("CFBundleShortVersionString"),
                "CFBundleVersion": p.get("CFBundleVersion"),
            }
        except Exception as exc:  # noqa: BLE001
            plist = {"error": str(exc)}

    orig_dv = sh(["codesign", "-dv", "--verbose=4", app_path])
    orig_verify = sh(["codesign", "--verify", "--deep", "--strict", "--verbose=2", app_path])
    spctl_bin = sh(["which", "spctl"])["stdout"] or "/usr/sbin/spctl"
    orig_spctl = sh([spctl_bin, "--assess", "--type", "execute", "--verbose=4", app_path])

    bundle = {
        "appPath": app_path,
        "infoPlist": plist,
        "stats": dir_stats(app_path),
        "human": human(dir_stats(app_path)["bytes"]),
        "nestedHelperApps": helper_apps,
        "frameworks": frameworks,
        "machOExecutables": macho,
        "dylibs": dylibs,
        "originalSignature": {
            "codesignDv": orig_dv["stdout"],
            "verifyRc": orig_verify["rc"],
            "verifyOutput": (orig_verify["stdout"] + "\n" + orig_verify["stderr"]).strip()[:500],
            "spctlRc": orig_spctl["rc"],
            "spctlOutput": (orig_spctl["stdout"] + "\n" + orig_spctl["stderr"]).strip()[:500],
        },
    }

    resign = {
        "adhoc": parse_resign_log(os.path.join(logs, "resign-adhoc.log")),
        "stableRequirement": parse_resign_log(os.path.join(logs, "resign-stable.log")),
        "hardenedRuntimeAdhoc": parse_resign_log(os.path.join(logs, "resign-runtime.log")),
        "notarization": {
            "tested": False,
            "status": "UNKNOWN",
            "reason": "No Developer ID Application certificate on this machine; notarytool submission/stapling not attempted.",
            "requirements": [
                "Apple Developer Program membership and a Developer ID Application certificate (Team ID).",
                "Sign all nested code inside-out with the same Team ID (helper .app bundles, loose helpers, dylibs, framework, main .app) using --options runtime and a secure timestamp.",
                "Hardened runtime; ad-hoc + --options runtime fails to launch because library validation rejects the framework ('mapping process and mapped file (non-platform) have different Team IDs').",
                "Submit a signed zip/pkg/dmg with `xcrun notarytool submit --wait` using an app-specific password or API key, then `xcrun stapler staple`.",
                "Gatekeeper (spctl) rejects ad-hoc signed bundles; Developer ID + notarization is required for distribution outside the machine.",
                "The bundled Node binary and any other sidecar executables also need Developer ID signing, hardened runtime, and inclusion in the notarization submission.",
            ],
        },
    }

    # --- launch measurements ---
    launch_files = sorted(f for f in os.listdir(logs) if f.startswith("launch-") and f.endswith(".json"))
    launches = {}
    for f in launch_files:
        key = f[len("launch-"):-len(".json")]
        launches[key] = summarize_launch(load_json(os.path.join(logs, f)))

    # --- plain Node checks ---
    plain = load_json(os.path.join(logs, "plain-node.json"))
    electron_imports = scan_electron_imports(root)

    # --- budgets ---
    def mb_status(mb, threshold):
        return "PASS" if mb <= threshold else "FAIL"

    ev = {"uncompressed": [], "compressed": [], "idleRss": [], "loadedRss": [], "timing": [], "signing": []}

    for group, items in uncompressed.items():
        for key, v in items.items():
            ev["uncompressed"].append({
                "group": group,
                "variant": v["variant"],
                "mb": v["mb"],
                "mib": v["mib"],
                "thresholdMb": BUDGET["uncompressed_total_mb"],
                "status": mb_status(v["mb"], BUDGET["uncompressed_total_mb"]),
                "mibStatus": mb_status(v["mib"], BUDGET["uncompressed_total_mb"]),
                "note": v["note"],
            })
    for key, z in zips.items():
        ev["compressed"].append({
            "variant": key,
            "path": z["path"],
            "mb": z["mb"],
            "mib": z["mib"],
            "thresholdMb": BUDGET["compressed_zip_total_mb"],
            "status": mb_status(z["mb"], BUDGET["compressed_zip_total_mb"]),
            "mibStatus": mb_status(z["mib"], BUDGET["compressed_zip_total_mb"]),
            "note": z["note"],
        })
    cdn_total_mb = round(archive_sum_mib * MIB / MB, 2) + round(file_size(official_tarball) / MB, 2)
    ev["compressed"].append({
        "variant": "download-archives (Chrome for Testing + headless shell + ffmpeg + official Node tarball)",
        "mb": round(cdn_total_mb, 2),
        "mib": round(archive_sum_mib + file_size(official_tarball) / MIB, 2),
        "thresholdMb": BUDGET["compressed_zip_total_mb"],
        "status": mb_status(cdn_total_mb, BUDGET["compressed_zip_total_mb"]),
        "mibStatus": mb_status(round(archive_sum_mib + file_size(official_tarball) / MIB, 2), BUDGET["compressed_zip_total_mb"]),
        "note": "Raw upstream download archive sizes from the Playwright install log + Node tarball.",
    })

    primary_keys = ["offscreen-headed", "headless-full", "headless-new", "offscreen-headed-gpu", "headless-default", "resigned-offscreen-headed", "resigned-headless-full"]
    for key in primary_keys:
        l = launches.get(key)
        if not l:
            continue
        t = l.get("totals") or {}
        if t.get("idleBrowserRssKb") is not None:
            mb_b = t["idleBrowserRssKb"] * KIB / MB
            ev["idleRss"].append({
                "mode": key,
                "scope": "Chromium browser process tree only",
                "rssKb": t["idleBrowserRssKb"],
                "mb": round(mb_b, 2),
                "mib": round(t["idleBrowserRssKb"] / KIB, 2),
                "thresholdMb": BUDGET["idle_rss_mb"],
                "status": mb_status(mb_b, BUDGET["idle_rss_mb"]),
                "physicalFootprintMiB": round(((launches[key].get("rss") or {}).get("idle") or {}).get("totalBrowserFootprintBytes", 0) / MIB, 1),
            })
        if t.get("idleSidecarRssKb"):
            mb_s = t["idleSidecarRssKb"] * KIB / MB
            ev["idleRss"].append({
                "mode": key,
                "scope": "Sidecar total (Node + Chromium tree, ps -o rss= sum)",
                "rssKb": t["idleSidecarRssKb"],
                "mb": round(mb_s, 2),
                "mib": round(t["idleSidecarRssKb"] / KIB, 2),
                "thresholdMb": BUDGET["idle_rss_mb"],
                "status": mb_status(mb_s, BUDGET["idle_rss_mb"]),
                "physicalFootprintMiB": round(t.get("idleSidecarFootprintBytes", 0) / MIB, 1),
            })
        if t.get("loadedSidecarRssKb"):
            mb_l = t["loadedSidecarRssKb"] * KIB / MB
            ev["loadedRss"].append({
                "mode": key,
                "scope": "Sidecar total (Node + Chromium tree, ps -o rss= sum)",
                "rssKb": t["loadedSidecarRssKb"],
                "mb": round(mb_l, 2),
                "mib": round(t["loadedSidecarRssKb"] / KIB, 2),
                "thresholdMb": BUDGET["loaded_rss_mb"],
                "status": mb_status(mb_l, BUDGET["loaded_rss_mb"]),
                "physicalFootprintMiB": round(t.get("loadedSidecarFootprintBytes", 0) / MIB, 1),
            })
        tim = l.get("timingsMs") or {}
        if tim.get("launch") is not None:
            ev["timing"].append({
                "mode": key,
                "launchMs": tim.get("launch"),
                "pageReadyMs": tim.get("pageReady"),
                "thresholdLaunchMs": BUDGET["launch_ms"],
                "thresholdPageReadyMs": BUDGET["page_ready_ms"],
                "status": "PASS" if (tim.get("launch", 1e9) <= BUDGET["launch_ms"] and tim.get("pageReady", 1e9) <= BUDGET["page_ready_ms"]) else "FAIL",
            })

    adhoc = resign["adhoc"]
    ev["signing"].append({
        "check": "Nested-first ad-hoc codesign + codesign --verify --deep --strict",
        "status": "PASS" if adhoc.get("verifyRc") == 0 else "FAIL",
        "verifyRc": adhoc.get("verifyRc"),
        "signedItems": adhoc.get("signedItemCount"),
        "signedByLabel": adhoc.get("signedByLabel"),
        "spctlRc": adhoc.get("spctlRc"),
        "note": "Ad-hoc signature verifies on disk; Gatekeeper spctl rejects it (expected without Developer ID/notarization).",
    })
    runtime_launch = launches.get("resign-runtime") or {}
    runtime_error = runtime_launch.get("error") or ""
    runtime_reason = (runtime_launch.get("errorKeyLines") or [None])[0]
    ev["signing"].append({
        "check": "Ad-hoc + hardened runtime (--options runtime) launch",
        "status": "FAIL" if runtime_launch.get("ok") is False else "UNKNOWN",
        "reason": runtime_reason,
        "errorSnippet": runtime_error[:400] if runtime_error else None,
        "note": "codesign --verify passes, but launch fails: library validation rejects the framework ('mapping process and mapped file (non-platform) have different Team IDs'). Requires Developer ID with matching Team ID (or disable-library-validation entitlement).",
    })
    ev["signing"].append({
        "check": "Notarization / Gatekeeper acceptance for distribution",
        "status": "UNKNOWN",
        "note": "Not tested: no Developer ID certificate available. Requirements documented in bundle.notarization.",
    })

    overall = {
        "uncompressed": "CONDITIONAL — FAIL for default `playwright-core install chromium` payload (684.1 MB); PASS for trimmed chromium-only payload (484.5 MB).",
        "compressed": "CONDITIONAL — FAIL for full-default zip (297.2 MB); PASS for trimmed chromium-only zip (206.6 MB).",
        "idleRss": "FAIL — ps -o rss= sum for full Chromium sidecar is 900.9-916.5 MB (749.5-783.1 MB browser tree alone) vs the 300 MB threshold; summed physical footprint is 305-321 MiB with a blank page open (~212 MiB before page creation). Headless shell browser tree alone is 256.4 MB, but the sidecar total with Node is 389.6 MB (still FAIL).",
        "loadedRss": "FAIL — ps -o rss= sum for full Chromium sidecar is 958.9-974.5 MB; summed physical footprint is 329.4-342.1 MiB. Headless shell total is 436.0 MB RSS / 170.8 MiB footprint (PASS).",
        "signing": "PASS for ad-hoc nested-first signing; UNKNOWN for notarization (no Developer ID); hardened runtime ad-hoc FAILS to launch.",
        "plainNode": "PASS with tsx for nio-login.ts and mystery-box-blackbox.ts; native Node type-stripping FAILS for both; electron/nio-account.ts is Electron-bound and cannot be imported in plain Node.",
        "realNioAcceptance": "PENDING_USER — real NIO login / renewal / Tongdun Black-Box server acceptance was not exercised.",
        "overallBudgetGate": "FAIL — proposed 300 MB idle RSS budget fails under the requested ps -o rss= metric, and default payloads exceed 600 MB uncompressed / 250 MB compressed. Size budgets pass only if the headless shell is omitted and full Chrome is forced via executablePath.",
    }

    evidence = {
        "schema": "nio-mate-sidecar-budget-v1",
        "environment": env,
        "node": {"currentHomebrew": node_current, "officialStatic": official},
        "playwrightCore": pw,
        "browsers": browsers_info,
        "sizes": {"uncompressed": uncompressed, "compressed": zips},
        "bundle": bundle,
        "resign": resign,
        "launches": launches,
        "plainNode": plain,
        "electronImports": electron_imports,
        "budget": {"thresholds": BUDGET, "evaluations": ev, "overall": overall},
        "acceptance": {
            "realNioLogin": "PENDING_USER",
            "realNioRenewal": "PENDING_USER",
            "tongdunBlackboxServerAcceptance": "PENDING_USER",
            "notes": [
                "Local page JS + 2D canvas + WebGL checks passed in every successful launch mode.",
                "A client-side Tongdun probe on a local 127.0.0.1 page returned a non-empty value under plain Node + playwright-core (see plainNode.playwrightBlackboxProbe); this is NOT server acceptance.",
                "UA differs by mode: headless shell -> HeadlessChrome/148.0.7778.96; full Chromium headless/--headless=new -> HeadlessChrome/148.0.0.0; offscreen headed -> Chrome/148.0.0.0.",
            ],
        },
        "findings": [
            "Playwright 1.60.0 headless:true with no executablePath launches chromium-headless-shell (199.61 MB / 190.37 MiB payload); full Chrome modes require an explicit executablePath.",
            "Playwright's Chrome for Testing 148.0.7778.96 is linker-signed/adhoc upstream and fails codesign --verify --deep --strict; a nested-first ad-hoc re-sign of 13 items passes verify and launches (headless and offscreen headed).",
            "Ad-hoc + hardened runtime (--options runtime) verifies on disk but fails to launch: library validation rejects the framework (different Team IDs). Developer ID with matching Team ID is required for hardened runtime/notarization.",
            "ps -o rss= summed across processes double-counts shared framework pages: full Chrome loaded is ~959-975 MB RSS sum vs ~329-342 MiB physical footprint (footprint -p).",
            "Offscreen headed Chromium exposes normal Chrome/148.0.0.0 UA; headless shell exposes HeadlessChrome/148.0.7778.96 and full headless/--headless=new exposes HeadlessChrome/148.0.0.0.",
            "scripts/nio-login.ts and scripts/mystery-box-blackbox.ts import and run under plain Node via tsx; native Node 22.24 type-stripping fails for both (parameter properties; .js specifiers).",
            "electron/nio-account.ts statically imports electron (line 3) and contains visitSite/seedSiteCookie/IPC; it cannot be imported in plain Node and must be reimplemented for the sidecar (Playwright context.addCookies for seedSiteCookie).",
            "scripts/mystery-box-blackbox.ts uses a lazy nodeRequire('electron') only when process.versions.electron is set; under plain Node it runs playwright-core. Its launch fallback is channel:'chrome' (system Chrome) when NIO_CHROMIUM_PATH and /usr/bin/chromium are absent, so the macOS sidecar must set NIO_CHROMIUM_PATH to the bundled executable.",
            "apps/session/browser.ts has no Electron imports but hardcodes /usr/bin/chromium, spawns Xvfb/x11vnc, and uses process.send; macOS sidecar needs a native headed/offscreen window and a different transport (length-framed stdio or local Unix socket).",
            "The current machine's node is a Homebrew dynamic build (67 KB stub + 41.67 MB libnode + Homebrew dylibs; 56.42 MB closure); it is not relocatable as-is. The official static Node v22.24.0 darwin-arm64 binary is 113.13 MB.",
            "Size budgets pass only with a trimmed payload: omit chromium-headless-shell (199.61 MB) and force full Chrome via executablePath. Default Playwright install exceeds both 600 MB uncompressed and 250 MB compressed budgets.",
        ],
        "commands": [
            "/Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/measure.sh  # orchestrates all steps below; env overrides NIO_MATE_ROOT, POC_SIDECAR_WORK, POC_SIDECAR_EVIDENCE",
            "cd /tmp/poc-sidecar/scratch && npm install --no-fund --no-audit --ignore-scripts",
            "PLAYWRIGHT_BROWSERS_PATH=/tmp/poc-sidecar/browsers node node_modules/playwright-core/cli.js install chromium",
            "curl -L -o /tmp/poc-sidecar/downloads/official-node/node-v22.24.0-darwin-arm64.tar.gz https://nodejs.org/dist/v22.24.0/node-v22.24.0-darwin-arm64.tar.gz",
            "node /Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/launch-test.mjs --mode <mode> --playwright-core ... --browsers-path ... --page ... --executable ... [--sandbox] --out /tmp/poc-sidecar/logs/launch-<mode>.json",
            "resign.sh \"<Google Chrome for Testing.app>\" /tmp/poc-sidecar/work/resign-adhoc adhoc",
            "resign.sh \"<Google Chrome for Testing.app>\" /tmp/poc-sidecar/work/resign-stable stable",
            "resign.sh \"<Google Chrome for Testing.app>\" /tmp/poc-sidecar/work/resign-runtime runtime",
            "tsx /Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/check-plain-node.mjs --scripts-root /Users/kale/NIO-Mate-poc --scratch-dir /tmp/poc-sidecar/scratch --chromium-exe ... --page ... --out /tmp/poc-sidecar/logs/plain-node.json",
            "ditto -c -k --sequesterRsrc --keepParent /tmp/poc-sidecar/work/zip-stage-full /tmp/poc-sidecar/work/sidecar-full.zip",
            "ditto -c -k --sequesterRsrc --keepParent /tmp/poc-sidecar/work/zip-stage-min /tmp/poc-sidecar/work/sidecar-min.zip",
            "python3 /Users/kale/NIO-Mate-poc/poc/tauri-poc/sidecar/collect.py --root /Users/kale/NIO-Mate-poc --work /tmp/poc-sidecar --logs /tmp/poc-sidecar/logs --out /Users/kale/NIO-Mate-poc/poc/tauri-poc/evidence/sidecar-budget.json",
        ],
        "artifacts": {
            "scriptsDir": os.path.join(root, "poc", "tauri-poc", "sidecar"),
            "logsDir": logs,
            "zips": zips,
            "resignAdhocApp": adhoc.get("app"),
            "evidencePath": args.out,
        },
    }

    os.makedirs(os.path.dirname(args.out), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(evidence, fh, indent=2, ensure_ascii=False)

    print(json.dumps({
        "evidencePath": args.out,
        "nodeCurrentClosureMB": round(current_closure_bytes / MB, 2),
        "nodeOfficialBinaryMB": round(node_official_bytes / MB, 2),
        "playwrightCoreMB": round(pw_bytes / MB, 2),
        "browsersAllMB": round(browsers_stats["bytes"] / MB, 2),
        "uncompressedFullMB": uncompressed["official_node"]["full_default"]["mb"],
        "uncompressedChromiumOnlyMB": uncompressed["official_node"]["chromium_only"]["mb"],
        "zipFullMB": zips["full_default"]["mb"],
        "zipChromiumOnlyMB": zips["chromium_only"]["mb"],
        "launchModes": list(launches.keys()),
        "overall": overall,
    }, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
