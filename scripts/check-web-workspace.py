#!/usr/bin/env python3
"""Check the standalone workspace in isolated Chromium against synthetic notes."""

import argparse
import base64
import json
import math
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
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



def graph_preferences(url):
    endpoint = urllib.parse.urljoin(url, "/workspace/graph-settings")
    with urllib.request.urlopen(endpoint, timeout=3) as response:
        return json.load(response)["preferences"] or {}


def exercise_graph_profiles(binary, project, config):
    def start(profile=None):
        args = [binary, "--project", project, "serve", "--port", "0"]
        if profile:
            args += ["--settings-profile", profile]
        app = subprocess.Popen(args, stdout=subprocess.PIPE, text=True,
                               env={**os.environ, "XDG_CONFIG_HOME": str(config)})
        servers.append(app)
        url = urllib.parse.urlsplit(app.stdout.readline().removeprefix("Serving ").strip())
        return f"{url.scheme}://{url.netloc}"

    def save(url, origin, preferences, initialize=False):
        request = urllib.request.Request(
            f"{url}/workspace/graph-settings",
            data=json.dumps({"preferences": preferences, "initialize": initialize}).encode(),
            headers={"Origin": origin, "Content-Type": "application/json"},
        )
        with urllib.request.urlopen(request, timeout=3) as response:
            return json.load(response)

    servers = []
    try:
        first, second, isolated = start(), start(), start("review")
        assert len({first, second, isolated}) == 3
        assert graph_preferences(first) == {}
        initial = {"physics": {"gravity": 0.007}}
        assert save(first, first, initial, initialize=True) == initial
        assert graph_preferences(second) == initial
        assert save(second, second, {"physics": {"gravity": 0.02}}, initialize=True) == initial
        save(second, second, {"physics": {"repulsion": 1640}})
        assert graph_preferences(first) == {"physics": {"gravity": 0.007, "repulsion": 1640}}
        assert graph_preferences(isolated) == {}
        save(isolated, isolated, {"physics": {"gravity": 0.02}})
        assert graph_preferences(isolated) == {"physics": {"gravity": 0.02}}
        try:
            save(first, second, {"physics": {"gravity": 0.08}})
        except urllib.error.HTTPError as error:
            assert error.code == 403
        else:
            raise AssertionError("Another origin could modify the graph profile")
        assert graph_preferences(first)["physics"]["gravity"] == 0.007
    finally:
        for app in servers:
            app.terminate()
            app.wait(timeout=5)

def exercise(app, browser, root, screenshots):
    startup_url = app.stdout.readline().removeprefix("Serving ").strip()
    startup = urllib.parse.urlsplit(startup_url)
    assert startup.hostname == "127.0.0.1", startup_url
    url = f"{startup.scheme}://{startup.netloc}"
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

    def send_keys(selector, key):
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

    # Delay the worker on a connected graph with many communities. Opening
    # must paint its initial positions while the worker is still gated.
    command("POST", "/goog/cdp/execute", {"cmd": "Emulation.setEmulatedMedia", "params": {
        "features": [{"name": "prefers-reduced-motion", "value": "no-preference"}],
    }})
    fixture = command("POST", "/goog/cdp/execute", {
        "cmd": "Page.addScriptToEvaluateOnNewDocument",
        "params": {"source": """
          const size = 6, groups = 30;
          const nodes = Array.from({length: size * groups}, (_, id) => ({id, title: String(id)}));
          const edges = [];
          for (let i = 0; i < nodes.length; i++) {
            const start = i - i % size;
            for (let j = i + 1; j < start + size; j++) edges.push({source: i, target: j});
            if (i % size === 0 && i + size < nodes.length) edges.push({source: i, target: i + size});
          }
          const fetchPage = window.fetch.bind(window);
          window.fetch = (input, ...args) => {
            const path = new URL(input, location.href).pathname;
            if (path === '/workspace/graph-data') return Promise.resolve(Response.json({
              nodes, edges, generation: 'progressive-fixture',
            }));
            if (path === '/workspace/generation') return Promise.resolve(Response.json('progressive-fixture'));
            return fetchPage(input, ...args);
          };
          const arc = CanvasRenderingContext2D.prototype.arc;
          CanvasRenderingContext2D.prototype.arc = function(...args) {
            if (this.canvas.matches('.graph-canvas')) window.fixtureSeedPainted = true;
            return arc.apply(this, args);
          };
          window.Worker = class extends Worker {
            postMessage(message) {
              if (message.type !== 'layout') return super.postMessage(message);
              window.fixtureAccelerates = message.accelerate;
              window.releaseFixtureWorker = () => {
                this.addEventListener('message', ({data}) => {
                  if (!data.done) window.fixtureWorkerMoves = true;
                });
                super.postMessage(message);
              };
            }
          };
        """},
    })["identifier"]
    try:
        command("POST", "/url", {"url": startup_url})
        check("window.fixtureAccelerates && window.fixtureSeedPainted && typeof window.releaseFixtureWorker === 'function'",
              "The community layout was not painted before its worker started")
        assert inspect("return !window.fixtureWorkerMoves;")
        inspect("window.releaseFixtureWorker();")
        check("window.fixtureWorkerMoves", "The worker did not publish progressive positions")
    finally:
        command("POST", "/goog/cdp/execute", {
            "cmd": "Page.removeScriptToEvaluateOnNewDocument", "params": {"identifier": fixture},
        })
        command("POST", "/goog/cdp/execute", {
            "cmd": "Emulation.setEmulatedMedia", "params": {"features": []},
        })

    command("POST", "/url", {"url": startup_url})
    check("""(
      document.body.classList.contains('pkms-graph-visible')
        && document.querySelector('.graph-canvas').width > 0
        && document.querySelector('[data-graph-mode]').getAttribute('aria-label') === 'Neighbors'
        && !document.querySelector('[data-graph-selection]').textContent
    )""", "Startup did not open the global graph")
    command("POST", "/url", {"url": url + "/?file=" + urllib.parse.quote(root.name + ":start.org", safe="")})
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

    # A note and its heading locations share one Recent row.
    inspect("""
      const key = 'pkms-reader-recent';
      const [reader] = JSON.parse(sessionStorage.getItem(key));
      const legacy = {title: reader.title, href: reader.href, kind: 'Recent'};
      sessionStorage.setItem(key, JSON.stringify([
        {...legacy, href: legacy.href + '&line=9#h-9'},
        {...legacy, href: legacy.href + '&line=12#h-12'},
        legacy,
      ]));
    """)
    click("[data-search-open]")
    query = "#launcher-query"
    selected = "document.querySelector('#launcher-results [aria-selected=true]')"

    def search(value, scope):
        send_keys(query, "\ue009a\ue000\ue003" + value)
        check(f"document.querySelector('.launcher-scopes [aria-pressed=true]')?.dataset.scope === '{scope}'"
              " && !document.querySelector('#launcher-results').inert", f"Search did not settle for {value}")

    check("!document.querySelector('#launcher-results').inert", "Initial search did not settle")
    assert inspect("""
      return [...document.querySelectorAll('#launcher-results li')]
        .filter(row => row.querySelector('.result-kind').textContent === 'Recent')
        .map(row => row.querySelector('.result-title').textContent);
    """) == ["Field notebook"]
    assert inspect("""
      const label = document.querySelector('#launcher-title').getBoundingClientRect();
      const all = document.querySelector('.launcher-scopes button').getBoundingClientRect();
      const close = document.querySelector('.launcher-header > button').getBoundingClientRect();
      return label.right < all.left && label.top < all.bottom && all.top < label.bottom
        && close.top === all.top && close.height === all.height;
    """)
    search(note_id(1), "All")
    assert inspect(f"return {selected}.querySelector('.result-title').textContent;") == "Routing notes"
    search("@tags field", "Tags")
    assert inspect(f"return {selected}.querySelector('.result-title').textContent;") == "#field"
    search("@text", "Text")
    assert inspect(f"return {selected}.querySelector('.result-kind').textContent.startsWith('Text');")
    search("@text verified", "Text")
    assert inspect(f"return {selected}.querySelector('.result-kind').textContent;") == "Text · Heading 2"
    search("@text on timeout the engine reports", "Text")
    assert inspect(f"""
      const excerpt = {selected}.querySelector('.result-excerpt');
      return excerpt?.textContent.startsWith('…') && excerpt.textContent.endsWith('…')
        && [...excerpt.querySelectorAll('mark')].slice(0, 5).map(mark => mark.textContent.toLowerCase()).join(' ')
          === 'on timeout the engine reports';
    """), "The excerpt did not show and highlight the closest full match"
    search("@all", "All")
    assert inspect(f"return {selected}.querySelector('.result-kind').textContent;") == "Recent"
    search("@notes", "Note")
    assert inspect(f"return {selected}.querySelector('.result-kind').textContent;") == "Note"
    search("@headings", "Heading")
    assert inspect(f"return {selected}.querySelector('.result-kind').textContent;") == "Heading 2"
    search("@local", "Current")
    assert inspect("""
      return [...document.querySelectorAll('.launcher .result-title')].map(result => result.textContent);
    """) == ["Field notebook", "Calibration @notes", "Methods", "Outside context"]
    search("@headings @notes", "Heading")
    assert inspect(f"return {selected}.querySelector('.result-title').textContent;") == "Calibration @notes"
    search("@headings calibration", "Heading")
    assert inspect("return document.querySelector('#launcher-preview').hidden;")
    assert inspect("return !performance.getEntriesByType('resource').some(entry => entry.name.includes('/workspace/context?'));")
    click("#launcher-context")
    assert inspect("return document.activeElement.id === 'launcher-query';"), "Context moved focus away from search"
    check("document.querySelector('#launcher-preview strong')?.textContent === 'verified' && "
          "!document.querySelector('#launcher-preview').hidden", "Context did not render Org formatting")
    assert inspect("""
      const preview = document.querySelector('#launcher-preview');
      return preview.previousElementSibling.matches('.launcher-footer')
        && !preview.textContent.includes('Routing notes')
        && !preview.textContent.includes('Outside context');
    """)
    screenshot("search-context.png")
    search("@text on timeout the engine reports", "Text")
    check("document.querySelector('#launcher-preview strong mark')?.textContent === 'engine'",
          "Context did not highlight the selected text result")
    screenshot("search-excerpt.png")
    search('@text "engine reports"', "Text")
    check("document.querySelector('#launcher-context').checked && "
          "document.querySelector('#launcher-preview strong mark')?.textContent === 'engine' && "
          "[...document.querySelectorAll('#launcher-preview mark')].some(mark => mark.textContent.trim() === 'reports')",
          "Context lost its setting or failed to highlight a phrase across Org formatting")
    search("@text Engine", "Text")
    check("""(
      [...document.querySelectorAll('#launcher-preview mark')].map(mark => mark.textContent).join() === 'Engine'
        && document.querySelector('#launcher-results .result-excerpt mark')?.textContent === 'Engine'
    )""", "Smart case did not restrict the excerpt and preview highlights")
    search("@text ENgine", "Text")
    assert inspect("return !document.querySelector('#launcher-results').children.length;")
    search("@headings", "Heading")
    send_keys(query, "\ue015")  # ArrowDown
    check("document.querySelector('#launcher-preview .heading-uuid')?.textContent === " + json.dumps(note_id(500)),
          "Context did not follow keyboard selection to a heading with an ID")
    assert inspect("return !document.querySelector('#launcher-preview').textContent.includes('Outside context');")
    send_keys(query, "\ue013")  # ArrowUp
    click(".launcher-footer label")
    assert inspect("return document.activeElement.id === 'launcher-query';"), "The Context label moved focus"
    assert inspect("return document.querySelector('#launcher-preview').hidden;")
    send_keys(query, "\ue004")  # Tab
    assert inspect("return document.activeElement.id === 'launcher-context';")
    send_keys("#launcher-context", " ")
    assert inspect("return document.activeElement.id === 'launcher-context' && document.activeElement.checked;")
    send_keys(query, "\ue007")  # Enter
    check("document.querySelector('#workspace-note')?.dataset.section && location.hash.startsWith('#h-')",
          "Search did not open the selected heading")
    assert inspect("""
      const rows = JSON.parse(sessionStorage.getItem('pkms-reader-recent'));
      return rows.length === 1 && rows[0].href === location.pathname + location.search + location.hash;
    """), "Visiting a heading created a duplicate recent note or lost the latest location"
    command("POST", "/back", {})
    check("!location.hash && !document.querySelector('#workspace-note')?.dataset.section",
          "Back did not return to the note before heading navigation")
    click("[data-search-open]")
    assert inspect("return document.querySelector('#launcher-context').checked;")
    click(".launcher-header button[type=submit]")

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
      window.fixtureLayoutPositions = new Set();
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
            else {
              window.fixtureLayoutFrames++;
              window.fixtureLayoutPositions.add(event.data.coordinates.slice(0, 8).join(','));
            }
          });
        }
        postMessage(message) {
          if (message.type === 'layout') {
            window.fixtureLayoutsRequested.push(message.heat);
            if (message.heat === 'initial') window.fixtureInitialLayout = message;
          }
          if (message.physics) window.fixturePhysics.push(message.physics);
          return super.postMessage(message);
        }
      };
      const prototype = CanvasRenderingContext2D.prototype;
      const begin = prototype.beginPath;
      const clear = prototype.clearRect;
      const arc = prototype.arc;
      const ellipse = prototype.ellipse;
      const stroke = prototype.stroke;
      const lineTo = prototype.lineTo;
      const fill = prototype.fill;
      const fillText = prototype.fillText;
      window.fixtureLabels = [];
      let lastArc = null;
      let lastEllipse = null;
      let pathNodes = 0;
      window.fixtureTargetDuringFit = [];
      prototype.beginPath = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          pathNodes = 0;
          lastEllipse = null;
        }
        return begin.apply(this, args);
      };
      prototype.clearRect = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          window.fixtureNodeDraws = 0;
          window.fixtureColorBatches = {};
          window.fixtureLargestRadius = 0;
          window.fixtureLabels = [];
          window.fixtureHoverRing = null;
          window.fixtureBoldLabels = [];
          window.fixtureHoverLabelBounds = null;
          window.fixtureViewFrames++;
        }
        return clear.apply(this, args);
      };
      prototype.arc = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          ++window.fixtureNodeDraws;
          ++pathNodes;
          window.fixtureLargestRadius = Math.max(window.fixtureLargestRadius, args[2]);
          if (Math.abs(this.globalAlpha - .32) < .01) window.fixtureDimDraws++;
          lastArc = args;
        }
        return arc.apply(this, args);
      };
      prototype.fillText = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          window.fixtureLabels.push(args[0]);
          if (this.font.startsWith('bold ')) {
            window.fixtureBoldLabels.push(args[0]);
            const metrics = this.measureText(args[0]);
            window.fixtureHoverLabelBounds = [
              args[1] - metrics.actualBoundingBoxLeft, args[2] - metrics.actualBoundingBoxAscent,
              args[1] + metrics.actualBoundingBoxRight, args[2] + metrics.actualBoundingBoxDescent,
            ];
          }
        }
        return fillText.apply(this, args);
      };
      prototype.ellipse = function(...args) {
        if (this.canvas.matches('.graph-canvas')) {
          lastEllipse = args.slice(0, 2);
          window.fixtureHoverRing = lastEllipse;
        }
        return ellipse.apply(this, args);
      };
      function recordSelected(canvas, [x, y]) {
        window.fixtureTargetDuringFit.push(x >= 0 && y >= 0
          && x <= canvas.clientWidth && y <= canvas.clientHeight);
      }
      prototype.stroke = function(...args) {
        if (lastEllipse && this.canvas.matches('.graph-canvas') && this.strokeStyle === '#323444') {
          recordSelected(this.canvas, lastEllipse);
        }
        return stroke.apply(this, args);
      };
      prototype.fill = function(...args) {
        if (pathNodes && this.canvas.matches('.graph-canvas')) {
          window.fixtureColorBatches[this.fillStyle] =
            (window.fixtureColorBatches[this.fillStyle] ?? 0) + pathNodes;
        }
        if (lastArc && this.canvas.matches('.graph-canvas') && this.fillStyle === '#323444') {
          recordSelected(this.canvas, lastArc);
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
    assert inspect("""
      const {coordinates, endpoints} = window.fixtureInitialLayout;
      const count = coordinates.length / 2;
      const distance = (a, b) => Math.hypot(coordinates[2*a] - coordinates[2*b],
        coordinates[2*a+1] - coordinates[2*b+1]);
      let linked = 0, arbitrary = 0;
      for (let i = 0; i < endpoints.length; i += 2) {
        const a = endpoints[i], b = endpoints[i+1];
        linked += distance(a, b);
        arbitrary += distance(a, (b + Math.floor(count / 2)) % count);
      }
      return count === 452 && coordinates.every(Number.isFinite) && linked < arbitrary / 2;
    """), "Initial placement did not bring the fixture's linked notes together"

    # Advance the worker clock by one batch per tick. Check that the first
    # two snapshots arrive on consecutive batches regardless of host load.
    assert inspect("""
      const source = `
        let clock = 0;
        performance.now = () => (clock += 10);
        const load = self.importScripts.bind(self);
        self.importScripts = path => load(new URL(path, "${location.origin}").href);
        importScripts("/workspace/graph-worker.js");
        const send = self.postMessage.bind(self);
        self.postMessage = data => send({ clock, done: data.done });
      `;
      const url = URL.createObjectURL(new Blob([source], {type: "text/javascript"}));
      const worker = new Worker(url);
      return new Promise((resolve, reject) => {
        let first;
        worker.onerror = event => reject(new Error(event.message));
        worker.onmessage = ({data}) => {
          if (first === undefined && !data.done) first = data.clock;
          else resolve(!data.done && data.clock - first < 55);
        };
        worker.postMessage({type: "layout", motion: true, heat: "initial", revision: 1,
          coordinates: new Float32Array([0, 0, 30, 0]), endpoints: new Int32Array([0, 1]),
          physics: {repulsion: 910, linkStrength: .06, gravity: .01, settling: .016}});
      }).finally(() => { worker.terminate(); URL.revokeObjectURL(url); });
    """), "Initial layout skipped a small graph animation batch"

    # The WASM charge path must keep D3's coordinates, including when D3
    # falls back to its own shared random source for coincident positions.
    assert inspect("""
      const source = `
        let chargeCalls = 0;
        const load = self.importScripts.bind(self);
        const request = self.fetch.bind(self);
        self.importScripts = path => load(new URL(path, "${location.origin}").href);
        self.fetch = path => request(new URL(path, "${location.origin}").href);
        const instantiate = WebAssembly.instantiate;
        WebAssembly.instantiate = async (...args) => {
          const loaded = await instantiate(...args);
          const exports = loaded.instance.exports;
          return {instance: {exports: {...exports, charge_apply: (...args) => {
            chargeCalls++;
            return exports.charge_apply(...args);
          }}}};
        };
        importScripts("/workspace/graph-worker.js");
        const send = self.postMessage.bind(self);
        self.postMessage = (data, transfer) => send({...data, chargeCalls}, transfer);
      `;
      const url = URL.createObjectURL(new Blob([source], {type: "text/javascript"}));
      const settle = (accelerate) => {
        const worker = new Worker(url);
        return new Promise((resolve, reject) => {
          worker.onerror = event => reject(new Error(event.message));
          worker.onmessage = ({data}) => { if (data.done) resolve(data); };
          worker.postMessage({type: "layout", motion: false, heat: "initial", revision: 1, accelerate,
            coordinates: new Float32Array([0, 0, 0, 0, 40, 0, 68, 20, -35, 40, 20, -70]),
            endpoints: new Int32Array([0, 2, 1, 2, 2, 3, 0, 4, 3, 5]),
            physics: {repulsion: 1640, linkStrength: .09, gravity: .007, settling: .005}});
        }).finally(() => worker.terminate());
      };
      return Promise.all([settle(false), settle(true)]).then(([plain, fast]) =>
        fast.backend === "d3" && fast.chargeCalls === 600 && plain.chargeCalls === 0 &&
          fast.coordinates.every((value, i) => value === plain.coordinates[i])
      ).finally(() => URL.revokeObjectURL(url));
    """), "Accelerated charge changed the D3 layout or skipped the WASM kernel"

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
        && !document.querySelector('.graph-settings-controls button[type=submit]')
        && document.querySelector('[name=graph-nodes][value=all]').checked
        && !document.querySelector('[name=graph-dailies]').checked;
    """)
    degree = "[name=graph-coloring][value=degree]"
    groups = "[name=graph-coloring][value=groups]"
    assert inspect(f"return document.querySelector('{groups}').checked;")
    check("""Object.values(window.fixtureColorBatches).filter(count => count >= 35).length >= 8""",
          "Densely connected sets did not get distinct group colors by default")
    assert inspect("""
      return [document.querySelector('#graph-label-zoom').valueAsNumber,
              document.querySelector('#graph-label-length').valueAsNumber];
    """) == [.25, 18]
    layouts = inspect("return window.fixtureLayoutsRequested.length;")
    click(degree)
    check(f"document.querySelector('{degree}').checked && "
          "Object.keys(window.fixtureColorBatches).length < 8", "Degree coloring was not applied")
    assert inspect("return window.fixtureLayoutsRequested.length;") == layouts
    assert inspect("return document.querySelector('#graph-scroll-sensitivity').valueAsNumber;") == 25
    check_wheel_zoom(.0015)
    send_keys("#graph-scroll-sensitivity", "\ue010")  # End
    wait_for(lambda: graph_preferences(url).get("view", {}).get("scrollSensitivity") == 100,
             "Scroll sensitivity was not saved")
    check_wheel_zoom(.006)
    assert inspect("""
      return Array.from(document.querySelectorAll('.graph-physics input'), slider => slider.valueAsNumber);
    """) == [1640, .09, .007, .005]
    start, end, y = inspect("""
      const slider = document.getElementById('graph-repulsion');
      const rect = slider.getBoundingClientRect();
      return [Math.round(rect.x + 8 + (rect.width - 16) * 1640 / 2000),
              Math.round(rect.x + rect.width * .72), Math.round(rect.y + rect.height / 2)];
    """)
    pointer(move_to(start, y), down, move_to(end, y, duration=180))
    try:
        check("window.fixturePhysics.at(-1)?.repulsion < 1600", "Slider did not update physics during the drag")
    finally:
        pointer(up)
    chosen = inspect("return document.getElementById('graph-repulsion').valueAsNumber;")
    assert 1100 < chosen < 1600
    assert inspect("return document.querySelector('output[for=graph-repulsion]').textContent;") == str(chosen)
    wait_for(lambda: graph_preferences(url).get("physics", {}).get("repulsion") == chosen,
             "Repulsion was not saved")
    click("[data-reset-physics]")
    check("window.fixturePhysics.at(-1)?.repulsion === 1640", "Reset did not restore the worker physics")
    wait_for(lambda: graph_preferences(url).get("physics", {}).get("repulsion") == 1640,
             "Reset repulsion was not saved")
    click("[name=graph-nodes][value=notes]")
    check("window.fixtureNodeDraws === 451", "Notes-only scope still drew the heading node")
    click("[name=graph-dailies]")
    check("window.fixtureNodeDraws === 452", "Daily note did not appear")
    send_keys("#graph-label-length", "\ue011")  # Home
    send_keys("#graph-label-zoom", "\ue011")
    check("window.fixtureLabels.includes('Fixt...')", "Canvas labels did not use the length slider or the literal suffix")
    send_keys("#graph-label-zoom", "\ue010")  # End
    check("window.fixtureLabels.length === 0", "Canvas labels ignored the minimum zoom")
    send_keys("#graph-label-zoom", "\ue011")
    wait_for(lambda: graph_preferences(url).get("labels") == {"zoom": 0, "length": 4},
             "Label settings were not saved")
    screenshot("settings.png")
    click("[data-graph-settings]")
    assert inspect("return !document.querySelector('.graph-settings').matches(':popover-open');")
    click(".graph-actions .theme-toggle")
    preferences = graph_preferences(url)
    assert preferences["notesOnly"] and preferences["dailies"]
    assert inspect("return localStorage.getItem('pkms-theme') === 'dark';")
    click("[data-graph-back]")
    check("location.pathname === '/' && !document.body.classList.contains('pkms-graph-visible')", "Back did not return to the reader")
    assert inspect("return window.fixtureCanvas.width === 0;")
    click('.note-body a[href^="/?file="]')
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
    send_keys("#graph-label-zoom", "\ue010")  # End
    click("[data-graph-settings]")
    point = wait_for(lambda: inspect(selected_pixel), "The node was not available to drag")
    pointer(move_to(*point))
    check(f"window.fixtureHoverRing?.every((value, axis) => Math.abs(value - {point}[axis]) < 2)"
          " && window.fixtureBoldLabels.includes('Rout...')",
          "Hover did not outline the draggable node and highlight its title below the label threshold")
    check(f"window.fixtureHoverLabelBounds?.[3] <= {point[1]} - 23",
          "The hovered title did not clear the cursor above the node")
    screenshot("graph-hover.png")
    pointer(move_to(24, 24))
    check("window.fixtureHoverRing === null && window.fixtureLabels.length === 0",
          "The hover ring and title did not clear when the pointer left the canvas")
    live_before = inspect("return window.fixtureLayoutFrames;")
    drag_target = [point[0] + 75, 10]
    pointer(move_to(*point), down, move_to(*drag_target, duration=90))
    check(f"window.fixtureLayoutFrames > {live_before}", "The physics worker did not move during the drag")
    dragged = inspect(selected_pixel)
    assert dragged and all(abs(a - b) < 5 for a, b in zip(dragged, drag_target)), dragged
    check(f"window.fixtureHoverLabelBounds?.[1] >= {drag_target[1]} + 30",
          "The hovered title did not clear the cursor below the node near the top edge")
    settled_before = inspect("return window.fixtureLayouts;")
    pointer(up)
    check(f"window.fixtureLayouts > {settled_before}", "The drag did not settle after release")
    assert inspect("return document.querySelector('[data-graph-selection]').textContent === 'Routing notes';")
    pointer(move_to(22, 320), down, up)
    check("!document.querySelector('[data-graph-selection]').textContent", "Clicking blank canvas kept the selection")

    command("POST", "/goog/cdp/execute", {"cmd": "Emulation.setEmulatedMedia", "params": {
        "features": [{"name": "prefers-reduced-motion", "value": "no-preference"}],
    }})
    check("!matchMedia('(prefers-reduced-motion: reduce)').matches", "Graph animations were not enabled")
    assert inspect("return document.querySelector('[data-graph-mode]').getAttribute('aria-label') === 'Neighbors';")

    def layout_counts():
        return inspect("""
          window.fixtureLayoutPositions.clear();
          return [window.fixtureLayouts, window.fixtureLayoutFrames, window.fixtureViewFrames];
        """)

    def check_live_layout(before):
        settled, moving, drawn = before
        check(f"window.fixtureLayouts > {settled}", "The live layout did not settle")
        assert inspect(f"return window.fixtureLayoutFrames >= {moving + 2};"), "The live layout did not animate"
        assert inspect("return window.fixtureLayoutPositions.size >= 2;"), "Existing nodes did not move while settling"
        check(f"window.fixtureViewFrames >= {drawn + 3}", "The graph did not redraw while settling")

    changes_before = inspect("return window.fixtureLayoutsRequested.filter(heat => heat === 'change').length;")
    before = layout_counts()
    added = root / "added.org"
    added.write_text(note(600, "Newly added"))
    check(request_count + " >= 2", "The visible graph never fetched the changed snapshot")
    wait_for(lambda: any(node["id"] == root.name + ":added.org" for node in graph_data()["nodes"]), "The new node was never published")
    check(f"window.fixtureLayoutsRequested.filter(heat => heat === 'change').length > {changes_before}",
          "The new node did not gently reheat the layout")
    check_live_layout(before)
    before = layout_counts()
    added.unlink()
    check(request_count + " >= 3", "The visible graph never fetched the deletion")
    wait_for(lambda: all(node["id"] != root.name + ":added.org" for node in graph_data()["nodes"]), "Deleted node remained")
    check_live_layout(before)
    before = layout_counts()
    (root / "next.org").write_text(note(1, "Routing notes revised"))
    check(request_count + " >= 4", "The visible graph never fetched the edit")
    check(f"window.fixtureLayoutsRequested.filter(heat => heat === 'change').length >= {changes_before + 3}",
          "Edits, additions and deletions did not each gently reheat the layout")
    check_live_layout(before)
    assert inspect("return document.querySelector('canvas') === window.fixtureCanvas;")
    command("POST", "/goog/cdp/execute", {"cmd": "Emulation.setEmulatedMedia", "params": {"features": []}})

    click("[data-graph-settings]")
    click(groups)
    wait_for(lambda: graph_preferences(url).get("coloring") == "groups", "Group coloring was not saved")
    command("POST", "/refresh", {})
    check("document.body.classList.contains('pkms-graph-visible')", "Reload did not restore the graph")
    click("[data-graph-settings]")
    check(f"document.querySelector('{groups}').checked", "Reload did not restore group coloring")
    assert inspect("return document.querySelector('#graph-scroll-sensitivity').valueAsNumber;") == 100

    # Cross the large-graph threshold through a real catalog refresh, then
    # switch back with the notes-only filter in the same document.
    inspect("""
      window.layoutBackends = [];
      window.Worker = class extends Worker {
        constructor(...args) {
          super(...args);
          this.addEventListener('message', ({data}) => {
            if (data.done && data.coordinates.every(Number.isFinite)) {
              window.layoutBackends.push([data.backend, data.coordinates.length / 2]);
            }
          });
        }
      };
    """)
    click('[name="graph-nodes"][value="all"]')
    (root / "large.org").write_text(note(600, "Large graph") + "".join(
        f"* Entry {i}\n:PROPERTIES:\n:ID: {note_id(i + 1000)}\n:END:\n"
        for i in range(10000)
    ))
    check("window.layoutBackends.some(([name, count]) => name === 'wasm' && count >= 10000)",
          "The served WASM worker did not settle the large graph")
    # The catalog refresh preserves the camera. Fit the newly expanded graph
    # before checking overview rendering.
    send_keys(".graph-canvas", "\ue00c")
    check("Number(document.querySelector('.graph-canvas').dataset.renderedClusters) > 0",
          "The large graph did not draw any overview clusters")
    screenshot("large-graph.png")
    inspect("window.layoutBackends = [];")
    click('[name="graph-nodes"][value="notes"]')
    check("window.layoutBackends.some(([name, count]) => name === 'd3' && count < 10000)",
          "Filtering the large graph did not restore the small graph worker")
    check("!document.querySelector('.graph-canvas').dataset.renderer",
          "The large graph surface remained active after filtering")


def exercise_project_links(binary, browser, root, config):
    root.mkdir()
    (root / "README.md").write_text("# Start\n\n[Guide](guide.md)\n")
    (root / "guide.md").write_text("# Guide\n")
    (root / "reference.org").write_text("#+title: Reference\n")
    (root / "source.txt").write_text("Indexed source\n")
    (root / ".pkms-graph.json").write_text(json.dumps({
        "version": 1,
        "documents": [{"path": "source.txt"}, {"path": "reference.org", "bibliography_only": True}],
        "edges": [
            {"source": "README.md", "target": "source.txt", "kind": "citation"},
            {"source": "source.txt", "target": "reference.org", "kind": "bibliography"},
        ],
    }))
    app = subprocess.Popen([binary, "--project", root, "serve", "--port", "0"],
                           stdout=subprocess.PIPE, text=True,
                           env={**os.environ, "XDG_CONFIG_HOME": str(config)})
    driver, session = browser

    def command(method, path, payload=None):
        return driver(method, "/session/" + session + path, payload)

    def inspect(script):
        return command("POST", "/execute/sync", {"script": script, "args": []})

    def click(selector):
        target = command("POST", "/element", {"using": "css selector", "value": selector})
        command("POST", "/element/" + next(iter(target.values())) + "/click", {})

    def check(expression, message):
        wait_for(lambda: inspect("return " + expression + ";"), message)

    start = app.stdout.readline().removeprefix("Serving ").strip()
    try:
        command("POST", "/goog/cdp/execute", {"cmd": "Page.addScriptToEvaluateOnNewDocument", "params": {
            "source": """
              const context = CanvasRenderingContext2D.prototype;
              let segments = 0;
              for (const [name, before] of Object.entries({
                clearRect: () => { window.linkStrokes = []; window.nodeArcs = 0; },
                beginPath: () => { segments = 0; },
                lineTo: () => { segments++; },
                arc: () => { window.nodeArcs++; },
                stroke: (ctx) => { if (segments) window.linkStrokes.push([ctx.strokeStyle, segments]); },
              })) {
                const original = context[name];
                context[name] = function(...args) {
                  if (this.canvas.classList.contains('graph-canvas')) before(this);
                  return original.apply(this, args);
                };
              }
            """,
        }})
        command("POST", "/url", {"url": start})
        check("window.nodeArcs === 3", "Project graph did not draw the initial nodes")
        click("[data-graph-settings]")
        assert inspect("""
          return !document.querySelector('[name=graph-index]').checked
            && !document.querySelector('[name=graph-arrows]').checked
            && document.querySelector('[name=graph-bibliography]').disabled
            && document.querySelector('[data-link-color=citation]').style.backgroundColor === 'rgb(6, 3, 92)';
        """)
        click("[name=graph-index]")
        click("[name=graph-arrows]")
        click("[name=graph-bibliography]")
        check("window.nodeArcs === 4", "Bibliography did not show its nodes")
        dialog = ".graph-color-dialog"
        code = "#graph-color-code"
        apply = dialog + " [type=submit]"

        def edit_color(kind, value):
            click(f"[data-link-color={kind}]")
            assert inspect(f"return document.querySelector('{dialog}').matches(':modal');")
            target = command("POST", "/element", {"using": "css selector", "value": code})
            path = "/element/" + next(iter(target.values()))
            command("POST", path + "/clear", {})
            command("POST", path + "/value", {"text": value})

        edit_color("ordinary", "#235ba1")
        click(apply)
        edit_color("citation", "rgb(158, 85, 23)")
        assert inspect("return document.querySelector('#graph-color-picker').value;") == "#9e5517"
        click(apply)
        edit_color("bibliography", "42, 128, 97")
        click(apply)
        check("window.linkStrokes?.length === 3 && ['#235ba1', '#9e5517', '#2a8061'].every(color => "
              "window.linkStrokes.some(([stroke, segments]) => stroke === color && segments === 3))",
              "Selected colors or link arrowheads were not drawn")
        edit_color("ordinary", "255, 0, 0")
        click("[data-color-cancel]")
        assert inspect("return document.querySelector('[data-link-color=ordinary]').style.backgroundColor;") == "rgb(35, 91, 161)"
        edit_color("ordinary", "256, 0, 0")
        assert not inspect(f"return document.querySelector('{code}').validity.valid;")
        click("[data-color-default]")
        assert inspect(f"return document.querySelector('{code}').validity.valid;")
        click(apply)
        wait_for(lambda: graph_preferences(start).get("ordinaryColor") == "auto",
                 "Reset link color was not saved")
        click("[name=graph-arrows]")
        check("window.linkStrokes?.length === 3 && window.linkStrokes.every(([, segments]) => segments === 1)",
              "Turning off arrowheads removed links or left arrows")
        click("[name=graph-index]")
        check("window.nodeArcs === 3 && window.linkStrokes?.length === 1"
              " && document.querySelector('[name=graph-bibliography]').disabled",
              "Turning off the index did not restore the ordinary graph")
        wait_for(lambda: graph_preferences(start).get("indexLinks") is False, "Index setting was not saved")
        command("POST", "/refresh", {})
        check("window.nodeArcs === 3 && window.linkStrokes?.length === 1"
              " && !document.querySelector('[name=graph-index]').checked"
              " && !document.querySelector('[name=graph-arrows]').checked"
              " && document.querySelector('[data-link-color=citation]').style.backgroundColor === 'rgb(158, 85, 23)'"
              " && document.querySelector('[data-link-color=bibliography]').style.backgroundColor === 'rgb(42, 128, 97)'",
              "Link preferences did not survive reload")
        click("[data-graph-settings]")
        click("[name=graph-index]")
        check("window.linkStrokes?.length === 2 && !document.querySelector('[name=graph-bibliography]').disabled",
              "Turning the index back on did not restore direct citation links")
        wait_for(lambda: graph_preferences(start).get("indexLinks") is True, "Enabled index was not saved")
        command("POST", "/refresh", {})
        check("window.linkStrokes?.length === 2 && document.querySelector('[name=graph-index]').checked",
              "Saved index setting did not override the default on reload")
    finally:
        app.terminate()
        app.wait(timeout=10)


def exercise_linked_sources(binary, browser, root):
    root.mkdir()
    (root / "notes").mkdir()
    (root / "project").mkdir()
    (root / "notes" / "guide.org").write_text(note(1, "Shared guide"))
    (root / "project" / "guide.md").write_text(
        "# Shared guide\n\n[Open the Org guide](../notes/guide.org)\n"
    )
    (root / "notes" / ".pkms.toml").write_text("[links]\ndocs = '../project'\n")
    driver, session = browser

    def command(method, path, payload=None):
        return driver(method, "/session/" + session + path, payload)

    def element(selector):
        result = command("POST", "/element", {"using": "css selector", "value": selector})
        return "/element/" + next(iter(result.values()))

    def click(selector):
        command("POST", element(selector) + "/click", {})

    def check(expression, message):
        wait_for(lambda: command("POST", "/execute/sync", {
            "script": "return " + expression + ";", "args": [],
        }), message)

    with subprocess.Popen(
        [binary, "--project", root / "notes", "serve", "--port", "0"],
        stdout=subprocess.PIPE, text=True, env={**os.environ, "XDG_CONFIG_HOME": str(root)},
    ) as app:
        try:
            startup = app.stdout.readline().removeprefix("Serving ").strip()
            command("POST", "/url", {"url": startup})
            click("[data-search-open]")
            check("document.querySelector('#launcher-source').options.length === 3", "Source options did not load")
            click('#launcher-source option[value="docs"]')
            command("POST", element("#launcher-query") + "/value", {"text": "Shared guide"})
            check("""(() => {
                const list = document.querySelector('#launcher-results');
                const rows = [...list.children];
                return !list.inert && rows.length && rows.every(row => row.textContent.includes('docs:guide.md'));
            })()""", "Launcher returned a result from another source")
            command("POST", element("#launcher-query") + "/value", {"text": "\ue007"})
            check("new URL(location.href).searchParams.get('file') === 'docs:guide.md'", "The selected result opened the wrong source")
            command("POST", "/execute/sync", {
                "script": """
                    document.querySelector(".note-body a[href*='notes%3Aguide.org']")
                      .dispatchEvent(new MouseEvent("mouseover", {bubbles: true}));
                """,
                "args": [],
            })
            check("!document.querySelector('#note-preview').hidden"
                  " && document.querySelector('#note-preview h1')?.textContent === 'Shared guide'",
                  "Hover did not preview the cross-source Org document")
            click("a[href*='notes%3Aguide.org']")
            check("new URL(location.href).searchParams.get('file') === 'notes:guide.org'", "Cross-source links did not open")

            command("POST", "/url", {"url": startup})
            click("[data-graph-settings]")
            check("document.querySelector('#graph-source').options.length === 3", "Graph source options did not load")
            click('#graph-source option[value="docs"]')
            click("[data-graph-settings]")
            canvas = element(".graph-canvas")
            command("POST", canvas + "/value", {"text": "\ue014"})
            check("document.querySelector('[data-graph-selection]').textContent.endsWith(' · docs')",
                  "Graph keyboard navigation selected a filtered node")
            command("POST", canvas + "/value", {"text": "\ue007"})
            check("new URL(location.href).searchParams.get('file') === 'docs:guide.md'", "Graph opened the wrong source")
        finally:
            app.terminate()
            app.wait(timeout=10)



def exercise_rag_reader(binary, browser, root):
    root.mkdir()
    (root / "guide + route.md").write_text(
        "# Routing handbook\n\n## River route\n\nRedwood citation.\n"
    )
    driver, session = browser

    def command(method, path, payload=None):
        return driver(method, "/session/" + session + path, payload)

    def evaluate(script):
        return command("POST", "/execute/sync", {"script": script, "args": []})

    def ready(url):
        with urllib.request.urlopen(url + "index/status", timeout=3) as response:
            status = json.load(response)
        assert status["phase"] != "failed", status
        return status["phase"] == "complete"

    with subprocess.Popen(
        [binary, "--project", root, "rag", "serve", "--port", "0"],
        stdout=subprocess.PIPE, text=True, env={
            **os.environ,
            "XDG_CONFIG_HOME": str(root),
            "PKMS_RAG_EMBEDDING_PROVIDER": "hash",
        },
    ) as app:
        try:
            startup = app.stdout.readline().removeprefix("Serving ").strip()
            wait_for(lambda: ready(startup), "RAG index did not finish")
            command("POST", "/url", {"url": startup})
            evaluate("""
                document.querySelector('#mode').value = 'bm25';
                document.querySelector('#query').value = 'redwood';
                document.querySelector('#search-form').requestSubmit();
            """)
            wait_for(
                lambda: evaluate("return document.querySelector('#results a.title')?.href;"),
                "Markdown RAG result was not linked",
            )
            link = command("POST", "/element", {"using": "css selector", "value": "#results a.title"})
            command("POST", "/element/" + next(iter(link.values())) + "/click", {})
            wait_for(lambda: evaluate("""
                return document.querySelector('#workspace-note')?.dataset.section === 'h-3'
                    && document.getElementById('h-3')?.textContent === 'River route'
                    && new URL(location.href).searchParams.get('path') === 'guide + route.md';
            """), "Markdown RAG result did not open its cited section")
        finally:
            app.terminate()
            app.wait(timeout=10)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/pkms"))
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if args.screenshots:
        args.screenshots.mkdir(parents=True, exist_ok=True)

    with (
        tempfile.TemporaryDirectory(prefix="pkms-workspace-") as temp,
        tempfile.TemporaryDirectory(prefix="pkms-browser-profile-") as chrome_profile,
        tempfile.TemporaryDirectory(prefix="pkms-browser-config-") as config,
    ):
        root = Path(temp)
        (root / "start.org").write_text(note(0, "Field notebook",
            f"#+filetags: :field:\n\n[[id:{note_id(1)}][Routing notes]]\n[[id:{note_id(2)}][Fixture 2]]\n\n"
            "* Methods :method:\n"
            f":PROPERTIES:\n:ID: {note_id(500)}\n:END:\n"
            "** Calibration @notes\nThe *verified* reading.\n\n"
            "The engine estimates the current response window by measuring a sequence of earlier operations. "
            "On timeout, the *engine* reports an error and advances the queue. "
            "Long-running operations may resume after the system clears the remaining work.\n\n"
            "Engine diagnostics include the current engine state.\n"
            "* Outside context\n"))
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
        with tempfile.TemporaryDirectory(prefix="pkms-graph-config-") as fixture_config:
            exercise_graph_profiles(args.binary.resolve(), root, fixture_config)
        app = subprocess.Popen(
            [args.binary.resolve(), "--project", root, "serve", "--port", "0"],
            stdout=subprocess.PIPE, text=True, env={**os.environ, "XDG_CONFIG_HOME": config},
        )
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
                    "--force-prefers-reduced-motion", "--user-data-dir=" + chrome_profile,
                ]}
            }}})["sessionId"]
            exercise(app, (driver, session), root, args.screenshots)
            exercise_project_links(args.binary.resolve(), (driver, session), root / "project",
                                   Path(config) / "link-test")
            exercise_linked_sources(args.binary.resolve(), (driver, session), root / "linked")
            rag = subprocess.run([args.binary.resolve(), "rag", "--help"], capture_output=True)
            if rag.returncode == 0:
                exercise_rag_reader(args.binary.resolve(), (driver, session), root / "rag-reader")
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
