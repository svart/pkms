#!/usr/bin/env python3
"""Measure the PKMS graph worker and renderer on synthetic graphs in Chromium."""

import argparse
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "crates/pkms-web/src/serve"
FIXTURE = Path(__file__).with_suffix(".js")
D3_NODES = 10_000
PAGE = b"""<!doctype html><meta charset="utf-8"><title>PKMS graph benchmark</title>
<style>body{margin:0}canvas{display:block;width:1200px;height:720px}</style>
<script type="module" src="/benchmark.js"></script>"""


class FixtureHandler(BaseHTTPRequestHandler):
    def __init__(self, request, address, server, *, assets):
        self.assets = assets
        super().__init__(request, address, server)

    def do_GET(self):
        path = self.path.partition("?")[0]
        if path not in self.assets:
            self.send_error(404)
            return
        content_type, content = self.assets[path]
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    def do_POST(self):
        if self.path != "/result":
            self.send_error(404)
            return
        result = json.loads(
            self.rfile.read(int(self.headers["Content-Length"]))
        )
        self.send_response(204)
        self.end_headers()
        self.server.result = result

    def log_message(self, *_):
        pass


def fixture_assets(wasm):
    files = {
        "/benchmark.js": FIXTURE,
        "/workspace/graph-worker.js": ASSETS / "graph-worker.js",
        "/workspace/graph-renderer.js": ASSETS / "graph-renderer.js",
        "/workspace/d3-force.js": ASSETS / "vendor/d3-force.js",
    }
    assets = {url: ("text/javascript", path.read_bytes()) for url, path in files.items()}
    assets["/"] = ("text/html", PAGE)
    if wasm:
        assets["/workspace/graph-layout.wasm"] = ("application/wasm", wasm.read_bytes())
    return assets


def run_case(args, size, layout):
    assets = fixture_assets(args.wasm if layout == "wasm" else None)
    handler = partial(FixtureHandler, assets=assets)
    with (
        ThreadingHTTPServer(("127.0.0.1", 0), handler) as server,
        tempfile.TemporaryDirectory(prefix="pkms-graph-browser-", ignore_cleanup_errors=True) as profile,
        tempfile.TemporaryFile() as browser_log,
    ):
        server.timeout = 0.25
        server.result = None
        url = f"http://127.0.0.1:{server.server_port}/?size={size}&layout={layout}&frames={args.frames}"
        browser = subprocess.Popen(
            [args.browser, "--headless", "--no-first-run", "--disable-background-networking",
             "--disable-dev-shm-usage", "--no-proxy-server", "--window-size=1280,800",
             "--force-device-scale-factor=1", f"--user-data-dir={profile}", *args.browser_arg, url],
            stdout=subprocess.DEVNULL, stderr=browser_log,
        )
        try:
            deadline = time.monotonic() + args.timeout
            while server.result is None and browser.poll() is None and time.monotonic() < deadline:
                server.handle_request()
            if server.result is None:
                browser_log.seek(max(0, browser_log.tell() - 3000))
                log = browser_log.read().decode(errors="replace").strip()
                raise RuntimeError(f"No browser result for {layout} at {size:,} nodes\n{log}")
            if "error" in server.result:
                raise RuntimeError(f"{layout} at {size:,} nodes: {server.result['error']}")
            return server.result
        finally:
            if browser.poll() is None:
                browser.terminate()
                try:
                    browser.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    browser.kill()
                    browser.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--browser", default="chromium")
    parser.add_argument("--browser-arg", action="append", default=[], metavar="CHROMIUM_FLAG")
    parser.add_argument("--wasm", type=Path, default=ASSETS / "graph-layout.wasm")
    parser.add_argument("--sizes", type=int, nargs="+", default=[10_000, 100_000, 1_000_000])
    parser.add_argument("--layout", choices=["wasm", "d3", "both"], default="both")
    parser.add_argument("--timeout", type=float, default=180, help="seconds per browser case")
    parser.add_argument("--frames", type=int, default=36, help="camera samples per renderer")
    args = parser.parse_args()
    if args.frames < 3:
        parser.error("--frames must be at least 3")
    if any(size < 10_000 or size > 1_000_000 for size in args.sizes):
        parser.error("--sizes must be between 10,000 and 1,000,000")
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    if args.layout != "d3" and not args.wasm.is_file():
        parser.error(f"WASM asset is missing at {args.wasm}")
    cases = []
    if args.layout != "d3":
        cases.extend((size, "wasm") for size in args.sizes)
    if args.layout != "wasm":
        cases.append((D3_NODES, "d3"))
    try:
        for size, layout in cases:
            print(json.dumps(run_case(args, size, layout)), flush=True)
    except (RuntimeError, OSError) as exc:
        parser.exit(1, f"{exc}\n")


if __name__ == "__main__":
    main()
