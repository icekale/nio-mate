#!/usr/bin/env python3
"""Reproduction helper for the O3 busy-port fallback evidence run (round 4).

Binds 127.0.0.1:17659 and holds it open until SIGTERM/SIGINT, so the POC server's
preferred-port bind fails with EADDRINUSE and falls back to an OS-assigned port.

The recorded round-4 run used an equivalent inline Python listener; see
evidence/verification/logs/origin-http-busy-fallback-listener.log.

Usage:
    python3 scripts/busy-port-listener.py [--port 17659] [--out listener.log] &
    PID=$!
    env -u POC_FORCE_PORT_FALLBACK -u POC_HOLD_OPEN -u POC_OPEN_DEVTOOLS \
        POC_AUTOTEST=origin-http ./target/debug/nio-mate-tauri-poc
    kill "$PID"
"""
from __future__ import annotations

import argparse
import os
import signal
import socket
import sys


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=17659)
    ap.add_argument("--out", default="")
    args = ap.parse_args()

    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    sock.bind(("127.0.0.1", args.port))
    sock.listen(16)

    msg = f"dummy-listener bound 127.0.0.1:{args.port} pid={os.getpid()}"
    if args.out:
        with open(args.out, "a", encoding="utf-8") as f:
            f.write(msg + "\n")
    print(msg, flush=True)

    def stop(_signum, _frame):
        try:
            sock.close()
        finally:
            sys.exit(0)

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)

    while True:
        try:
            conn, _addr = sock.accept()
            conn.close()
        except OSError:
            break
    return 0


if __name__ == "__main__":
    sys.exit(main())
