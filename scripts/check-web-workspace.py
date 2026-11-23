#!/usr/bin/env python3
"""Check the standalone workspace in isolated Chromium against synthetic notes."""

import argparse
import base64
import json
import math
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


def note_id(index):
    return f"aaaaaaaa-aaaa-4aaa-aaaa-{index:012x}"


def note(index, title, body=""):
    return f":PROPERTIES:\n:ID: {note_id(index)}\n:END:\n#+title: {title}\n\n{body}\n"


def wait_for(check, description):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.085)
    raise AssertionError(description)


def exercise(app, browser, root, screenshots):
    url = app.stdout.readline().removeprefix("Serving ").strip().rstrip("/")
    assert url.startswith("http://127.0.0.1:"), url
    driver, session = browser

    def command(method, path, payload=None):
        return driver(method, "/session/" + session + path, payload)

    def inspect(script):
        return command("POST", "/execute/sync", {"script": script, "args": []})

    def click(selector):
        target = command("POST", "/element", {"using": "css selector", "value": selector})
        command("POST", "/element/" + next(iter(target.values())) + "/click", {})

    def graph_data():
        with urllib.request.urlopen(url + "/workspace/graph-data", timeout=3) as response:
            return json.load(response)

    def check(expression, message):
        wait_for(lambda: inspect("return " + expression + ";"), message)

    def screenshot(name):
        if screenshots:
            image = base64.b64decode(command("GET", "/screenshot"))
            (screenshots / name).write_bytes(image)

    def slider_key(selector, key):
        target = command("POST", "/element", {"using": "css selector", "value": selector})
        command("POST", "/element/" + next(iter(target.values())) + "/value", {"text": key})

    def pointer(*actions):
        command("POST", "/actions", {"actions": [{
            "type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"},
            "actions": list(actions),
        }]})

    def move_to(x, y, duration=0):
        return {"type": "pointerMove", "origin": "viewport", "x": x, "y": y, "duration": duration}

    down, up = {"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0}

    command("POST", "/url", {"url": url + "/?id=" + note_id(0)})
    assert inspect("""
      const id = document.querySelector('.note-body h2 + .heading-uuid');
      return id?.checkVisibility() ? id.textContent : null;
    """) == note_id(500)
    for panel in (".contents-panel", ".backlinks-panel"):
        selector = json.dumps(panel)
        assert inspect(f"return document.querySelector({selector}).open;") is False, panel
        click(panel + " summary")
        assert inspect(f"return document.querySelector({selector}).open;") is True, panel
        click(panel + " summary")

    tag_styles = inspect("""
      return [...document.querySelectorAll('.note-body .tag, .note-tags .tag')].map(tag => {
        const style = getComputedStyle(tag);
        return [tag.tagName, style.fontSize, style.borderRadius, style.padding];
      });
    """)
    assert len(tag_styles) == 2 and all(row[0] == "SPAN" for row in tag_styles), tag_styles
    assert all(row[1:] == ["11.52px", "999px", "1.92px 7.2px"] for row in tag_styles), tag_styles

    controls = inspect("""
      return Array.from(document.querySelectorAll('.note-actions .workspace-icon'), button =>
        [button.getAttribute('aria-label'), button.dataset.tooltip,
         button.getBoundingClientRect().width, button.getBoundingClientRect().height,
         Boolean(button.querySelector('svg, img'))]);
    """)
    assert [row[0] for row in controls] == ["Search", "Focus graph", "Theme", "Open in Emacs"], controls
    assert all(label == tooltip and width == height == controls[0][2] and icon
               for label, tooltip, width, height, icon in controls), controls
    assert not inspect("return Boolean(document.querySelector('[data-graph-return]'));")
    assert len(graph_data()["nodes"]) == 453
    screenshot("reader.png")

    inspect("""
      const fetchPage = window.fetch.bind(window);
      window.fixtureRequests = [];
      window.fetch = (resource, options) => {
        window.fixtureRequests.push(new URL(resource, location.href).pathname);
        return fetchPage(resource, options);
      };
      const BrowserWorker = window.Worker;
      window.fixtureLayouts = 0;
      window.fixtureLayoutFrames = 0;
      window.fixtureViewFrames = 0;
      window.fixtureLayoutsRequested = [];
      window.fixturePhysics = [];
      window.fixtureDimDraws = 0;
      window.fixtureDimStrokes = 0;
      window.Worker = class extends BrowserWorker {
        constructor(...args) {
          super(...args);
          this.addEventListener('message', event => {
            if (event.data.done) window.fixtureLayouts++;
            else window.fixtureLayoutFrames++;
          });
        }
        postMessage(message) {
          if (message.type === 'layout') window.fixtureLayoutsRequested.push(message.heat);
          if (message.physics) window.fixturePhysics.push(message.physics);
          return super.postMessage(message);
        }
      };
      const prototype = CanvasRenderingContext2D.prototype;
      const clear = prototype.clearRect;
      const arc = prototype.arc;
      const ellipse = prototype.ellipse;
      const lineTo = prototype.lineTo;
      const fill = prototype.fill;
      const fillText = prototype.fillText;
      window.fixtureLabels = [];
      let lastArc = null;
      window.fixtureTargetDuringFit = [];
      prototype.clearRect = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          window.fixtureNodeDraws = 0;
          window.fixtureLargestRadius = 0;
          window.fixtureLabels = [];
          window.fixtureHoverRing = null;
          window.fixtureBoldLabels = [];
          window.fixtureViewFrames++;
        }
        return clear.apply(this, args);
      };
      prototype.arc = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          ++window.fixtureNodeDraws;
          window.fixtureLargestRadius = Math.max(window.fixtureLargestRadius, args[2]);
          if (Math.abs(this.globalAlpha - .32) < .01) window.fixtureDimDraws++;
          lastArc = args;
        }
        return arc.apply(this, args);
      };
      prototype.fillText = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          window.fixtureLabels.push(args[0]);
          if (this.font.startsWith('bold ')) window.fixtureBoldLabels.push(args[0]);
        }
        return fillText.apply(this, args);
      };
      prototype.ellipse = function(...args) {
        if (this.canvas.matches('.graph-canvas')) window.fixtureHoverRing = args.slice(0, 2);
        return ellipse.apply(this, args);
      };
      prototype.fill = function(...args) {
        if (lastArc && this.canvas.matches('.graph-canvas') && this.fillStyle === '#323444') {
          const [x, y] = lastArc;
          window.fixtureTargetDuringFit.push(x >= 0 && y >= 0
            && x <= this.canvas.clientWidth && y <= this.canvas.clientHeight);
        }
        return fill.apply(this, args);
      };
      prototype.lineTo = function(...args) {
        if (this.canvas.matches('.graph-canvas') && Math.abs(this.globalAlpha - .24) < .01) {
          window.fixtureDimStrokes++;
        }
        return lineTo.apply(this, args);
      };
    """)
    click("[data-current-graph]")
    check("document.body.classList.contains('pkms-graph-visible')", "The graph never opened")
    check("document.querySelector('[data-graph-selection]').textContent === 'Field notebook'",
          "Focus graph did not select the reading note")
    assert inspect("""
      const stage = document.querySelector('.graph-workspace');
      const canvas = stage.querySelector('canvas');
      const box = canvas.getBoundingClientRect();
      return box.x === 0 && box.y === 0 && box.width === innerWidth && box.height === innerHeight
        && !stage.querySelector('h1, .graph-caption, .graph-sidebar, [data-graph-fit], [data-graph-zoom]')
        && stage.querySelectorAll('.graph-actions .workspace-icon').length === 4;
    """)
    inspect("window.fixtureCanvas = document.querySelector('canvas');")
    request_count = "window.fixtureRequests.filter(path => path === '/workspace/graph-data').length"
    assert inspect("return " + request_count + ";") == 1, inspect("return window.fixtureRequests;")
    click("[data-graph-mode]")
    check("document.querySelector('[data-graph-mode]').getAttribute('aria-label') === 'Full graph'", "Neighbor mode did not open")
    click("[data-graph-mode]")
    check("document.querySelector('[data-graph-mode]').getAttribute('aria-label') === 'Neighbors'", "Full graph did not open")
    check("window.fixtureNodeDraws === 452 && window.fixtureLayouts > 0",
          "Full graph did not settle with every non-daily node")
    screenshot("graph.png")

    def motion_preference(value):
        command("POST", "/goog/cdp/execute", {"cmd": "Emulation.setEmulatedMedia", "params": {
            "features": [{"name": "prefers-reduced-motion", "value": value}],
        }})

    motion_preference("no-preference")
    check("!matchMedia('(prefers-reduced-motion: reduce)').matches", "Motion emulation did not change")
    inspect("""
      window.fixtureViewFrames = window.fixtureDimDraws = window.fixtureDimStrokes = 0;
      window.fixtureTargetDuringFit = [];
    """)
    click("[data-graph-mode]")
    check("window.fixtureViewFrames >= 3", "Neighbors fit jumped instead of animating")
    check("window.fixtureDimDraws > 0 && window.fixtureDimStrokes > 0",
          "Neighbors hid surrounding nodes or edges")
    assert inspect("""
      const label = document.querySelector('[data-graph-selection]');
      const bounds = label.getBoundingClientRect();
      return label.textContent === 'Field notebook' && bounds.y < 70
        && Math.abs(bounds.x + bounds.width / 2 - innerWidth / 2) < 1;
    """), "The selection title was not centered at the top"
    check("window.fixtureTargetDuringFit.length >= 4", "The highlight was not drawn during the glide")
    assert inspect("return window.fixtureTargetDuringFit.every(Boolean);"), "The selected node left the viewport during the glide"
    time.sleep(.46)
    screenshot("neighbors.png")
    motion_preference("reduce")
    click("[data-graph-mode]")
    check("window.fixtureNodeDraws === 452", "Full graph did not restore the overview")

    def wheel(delta):
        command("POST", "/actions", {"actions": [{
            "type": "wheel", "id": "wheel", "actions": [{
                "type": "scroll", "origin": "viewport", "x": 500, "y": 350,
                "deltaX": 0, "deltaY": delta, "duration": 0,
            }],
        }]})

    def check_wheel_zoom(rate):
        radius = inspect("return window.fixtureLargestRadius;")
        wheel(100)
        expected = radius * math.exp(-100 * rate * .4)
        check(f"Math.abs(window.fixtureLargestRadius - {expected}) < .02",
              "Wheel zoom did not match the active sensitivity")
        wheel(-100)
        check(f"Math.abs(window.fixtureLargestRadius - {radius}) < .02",
              "Reverse wheel movement did not restore zoom")

    click("[data-graph-settings]")
    assert inspect("""
      return document.querySelector('.graph-settings').matches(':popover-open')
        && !document.querySelector('.graph-settings button[type=submit]')
        && document.querySelector('[name=graph-nodes][value=all]').checked
        && !document.querySelector('[name=graph-dailies]').checked;
    """)
    assert inspect("return document.querySelector('#graph-scroll-sensitivity').valueAsNumber;") == 25
    check_wheel_zoom(.0015)
    slider_key("#graph-scroll-sensitivity", "\ue010")  # End
    assert inspect("return JSON.parse(localStorage.getItem('pkms-graph-settings')).view.scrollSensitivity;") == 100
    check_wheel_zoom(.006)
    assert inspect("""
      return Array.from(document.querySelectorAll('.graph-physics input'), slider => slider.valueAsNumber);
    """) == [910, .06, .01, .016]
    start, end, y = inspect("""
      const slider = document.getElementById('graph-repulsion');
      const rect = slider.getBoundingClientRect();
      return [Math.round(rect.x + 8 + (rect.width - 16) * 910 / 2000),
              Math.round(rect.x + rect.width * .72), Math.round(rect.y + rect.height / 2)];
    """)
    pointer(move_to(start, y), down, move_to(end, y, duration=180))
    try:
        check("window.fixturePhysics.at(-1)?.repulsion > 1100", "Slider did not update physics during the drag")
    finally:
        pointer(up)
    chosen = inspect("return document.getElementById('graph-repulsion').valueAsNumber;")
    assert chosen > 1100
    assert inspect("return document.querySelector('output[for=graph-repulsion]').textContent;") == str(chosen)
    assert inspect("return JSON.parse(localStorage.getItem('pkms-graph-settings')).physics.repulsion;") == chosen
    click("[data-reset-physics]")
    check("window.fixturePhysics.at(-1)?.repulsion === 910", "Reset did not restore the worker physics")
    assert inspect("return JSON.parse(localStorage.getItem('pkms-graph-settings')).physics.repulsion;") == 910
    click("[name=graph-nodes][value=notes]")
    check("window.fixtureNodeDraws === 451", "Notes-only scope still drew the heading node")
    click("[name=graph-dailies]")
    check("window.fixtureNodeDraws === 452", "Daily note did not appear")
    slider_key("#graph-label-length", "\ue011")  # Home
    slider_key("#graph-label-zoom", "\ue011")
    check("window.fixtureLabels.includes('Fixt...')", "Canvas labels did not use the length slider or the literal suffix")
    slider_key("#graph-label-zoom", "\ue010")  # End
    check("window.fixtureLabels.length === 0", "Canvas labels ignored the minimum zoom")
    slider_key("#graph-label-zoom", "\ue011")
    assert inspect("return JSON.parse(localStorage.getItem('pkms-graph-settings')).labels;") == {"zoom": 0, "length": 4}
    screenshot("settings.png")
    click("[data-graph-settings]")
    assert inspect("return !document.querySelector('.graph-settings').matches(':popover-open');")
    click(".graph-actions .theme-toggle")
    assert inspect("""
      const value = JSON.parse(localStorage.getItem('pkms-graph-settings'));
      return value.notesOnly && value.dailies && localStorage.getItem('pkms-theme') === 'dark';
    """)
    click("[data-graph-back]")
    check("location.pathname === '/' && !document.body.classList.contains('pkms-graph-visible')", "Back did not return to the reader")
    assert inspect("return window.fixtureCanvas.width === 0;")
    click(".note-body a[data-preview-id]")
    check("document.querySelector('main:not(.graph-workspace) h1')?.textContent === 'Routing notes'", "Linked note did not open")
    click("[data-current-graph]")
    check("document.querySelector('[data-graph-selection]').textContent === 'Routing notes'", "Graph did not refit to the new note")
    assert inspect("return document.querySelector('canvas') === window.fixtureCanvas;")
    assert inspect("return " + request_count + ";") == 1, inspect("return window.fixtureRequests;")

    # In the focused scene the selected node is painted in a unique color. Use its
    # actual rendered coordinates so this exercises pointer input, not a JS click.
    selected_pixel = """
      const c = window.fixtureCanvas;
      const p = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
      let x = 0, y = 0, count = 0;
      for (let i = 0; i < p.length; i += 4) {
        if (p[i] === 223 && p[i + 1] === 223 && p[i + 2] === 223 && p[i + 3] === 255) {
          x += i / 4 % c.width; y += Math.floor(i / 4 / c.width); count++;
        }
      }
      return count ? [Math.round(x / count * c.clientWidth / c.width),
        Math.round(y / count * c.clientHeight / c.height)] : null;
    """
    point = wait_for(lambda: inspect(selected_pixel), "The focused node was not painted")

    move = move_to(*point)
    pointer(move, down, up)
    time.sleep(.32)
    assert inspect("return location.pathname === '/workspace/graph';"), "A single click opened the note"
    pointer(move_to(36, 360))
    assert inspect("return document.querySelector('[data-graph-selection]').textContent === 'Routing notes';")
    pointer(move, down, up, down, up)
    check("location.pathname === '/' && document.querySelector('main:not(.graph-workspace) h1')?.textContent === 'Routing notes'",
          "Double-click did not open the node")
    command("POST", "/back", {})
    check("document.body.classList.contains('pkms-graph-visible')", "Browser Back did not reopen the graph")
    assert inspect("return document.querySelector('canvas') === window.fixtureCanvas;")
    assert inspect("return " + request_count + ";") == 1, inspect("return window.fixtureRequests;")

    check("document.querySelector('[data-graph-selection]').textContent === 'Routing notes'",
          "Graph did not restore the selected note")
    click("[data-graph-settings]")
    slider_key("#graph-label-zoom", "\ue010")  # End
    click("[data-graph-settings]")
    point = wait_for(lambda: inspect(selected_pixel), "The node was not available to drag")
    pointer(move_to(*point))
    check(f"window.fixtureHoverRing?.every((value, axis) => Math.abs(value - {point}[axis]) < 2)"
          " && window.fixtureBoldLabels.includes('Rout...')",
          "Hover did not outline the draggable node and highlight its title below the label threshold")
    pointer(move_to(24, 24))
    check("window.fixtureHoverRing === null && window.fixtureLabels.length === 0",
          "The hover ring and title did not clear when the pointer left the canvas")
    live_before = inspect("return window.fixtureLayoutFrames;")
    drag_target = [point[0] + 75, point[1] - 20]
    pointer(move_to(*point), down, move_to(*drag_target, duration=90))
    check(f"window.fixtureLayoutFrames > {live_before}", "The physics worker did not move during the drag")
    dragged = inspect(selected_pixel)
    assert dragged and all(abs(a - b) < 5 for a, b in zip(dragged, drag_target)), dragged
    settled_before = inspect("return window.fixtureLayouts;")
    pointer(up)
    check(f"window.fixtureLayouts > {settled_before}", "The drag did not settle after release")
    assert inspect("return document.querySelector('[data-graph-selection]').textContent === 'Routing notes';")
    pointer(move_to(22, 320), down, up)
    check("!document.querySelector('[data-graph-selection]').textContent", "Clicking blank canvas kept the selection")

    changes_before = inspect("return window.fixtureLayoutsRequested.filter(heat => heat === 'change').length;")
    added = root / "added.org"
    added.write_text(note(600, "Newly added"))
    check(request_count + " >= 2", "The visible graph never fetched the changed snapshot")
    wait_for(lambda: any(node["id"] == note_id(600) for node in graph_data()["nodes"]), "The new node was never published")
    check(f"window.fixtureLayoutsRequested.filter(heat => heat === 'change').length > {changes_before}",
          "The new node did not gently reheat the layout")
    added.unlink()
    check(request_count + " >= 3", "The visible graph never fetched the deletion")
    wait_for(lambda: all(node["id"] != note_id(600) for node in graph_data()["nodes"]), "Deleted node remained")
    (root / "next.org").write_text(note(1, "Routing notes revised"))
    check(request_count + " >= 4", "The visible graph never fetched the edit")
    check(f"window.fixtureLayoutsRequested.filter(heat => heat === 'change').length >= {changes_before + 3}",
          "Edits, additions and deletions did not each gently reheat the layout")
    assert inspect("return document.querySelector('canvas') === window.fixtureCanvas;")

    command("POST", "/refresh", {})
    check("document.body.classList.contains('pkms-graph-visible')", "Reload did not restore the graph")
    click("[data-graph-settings]")
    assert inspect("return document.querySelector('#graph-scroll-sensitivity').valueAsNumber;") == 100


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/pkms"))
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if args.screenshots:
        args.screenshots.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="pkms-workspace-") as temp:
        root = Path(temp)
        (root / "start.org").write_text(note(0, "Field notebook",
            f"#+filetags: :field:\n\n[[id:{note_id(1)}][Routing notes]]\n[[id:{note_id(2)}][Fixture 2]]\n\n"
            "* Methods :method:\n"
            f":PROPERTIES:\n:ID: {note_id(500)}\n:END:\n"))
        (root / "next.org").write_text(note(1, "Routing notes"))
        for i in range(2, 451):
            leader = 2 + (i - 2) // 45 * 45
            group = list(range(leader, min(leader + 45, 451)))
            neighbor = group[(i - leader + 4) % len(group)]
            links = {leader, neighbor} - {i}
            if i % 37 == 0:
                links.add((i + 61) % 451)
            body = "\n".join(f"[[id:{note_id(target)}][Fixture {target}]]" for target in sorted(links))
            (root / f"{i}.org").write_text(note(i, f"Fixture {i}", body))
        (root / "daily").mkdir()
        (root / "daily" / "fixture.org").write_text(note(501, "Daily fixture"))
        app = subprocess.Popen([args.binary.resolve(), "--db", root, "serve", "--port", "0"],
                               stdout=subprocess.PIPE, text=True)
        with socket.socket() as free_port:
            free_port.bind(("127.0.0.1", 0))
            port = free_port.getsockname()[1]
        chrome = subprocess.Popen(["chromedriver", f"--port={port}", "--allowed-ips=127.0.0.1"],
                                  stdout=subprocess.DEVNULL)
        session = None

        def driver(method, path, payload=None):
            body = json.dumps(payload).encode() if payload is not None else None
            request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=body, method=method,
                                             headers={"Content-Type": "application/json"})
            try:
                with urllib.request.urlopen(request, timeout=15) as response:
                    return json.load(response)["value"]
            except urllib.error.HTTPError as failure:
                raise RuntimeError(json.load(failure)["value"]["message"]) from failure

        def ready():
            try:
                return driver("GET", "/status")["ready"]
            except OSError:
                return False

        try:
            wait_for(ready, "ChromeDriver did not start")
            session = driver("POST", "/session", {"capabilities": {"alwaysMatch": {
                "browserName": "chrome", "goog:chromeOptions": {"args": [
                    "--headless", "--disable-dev-shm-usage", "--no-first-run", "--window-size=1400,950",
                    "--force-prefers-reduced-motion", "--user-data-dir=" + str(root / "chrome"),
                ]}
            }}})["sessionId"]
            exercise(app, (driver, session), root, args.screenshots)
            print("Workspace browser checks passed.")
        finally:
            try:
                if session:
                    driver("DELETE", "/session/" + session)
            finally:
                for process in (chrome, app):
                    process.terminate()
                    process.wait(timeout=10)


if __name__ == "__main__":
    main()
