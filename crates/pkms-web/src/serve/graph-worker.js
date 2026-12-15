const WASM_THRESHOLD = 10000;
const LARGE_GRAPH = 100000;

let engine, pending, animate, animateChange, initialAnimation, dragging, timer, revision, nodeCount;
let lastFrame, frames, batchMs;

self.onmessage = ({ data }) => {
  revision = data.revision;
  if (data.type === "layout") {
    initialize(data);
  } else if (pending) {
    // While WASM loads, the last pin and release capture the final drag state.
    if (data.type === "physics") pending.physics = data.physics;
    if (data.type === "pin") {
      pending.pin = data;
      pending.release = false;
    }
    if (data.type === "release") pending.release = true;
  } else if (engine) {
    apply(data);
    schedule();
  }
};

async function initialize(data) {
  clearTimeout(timer);
  timer = undefined;
  engine = undefined;
  const queued = pending = {};
  const { coordinates, motion, heat, accelerate } = data;
  nodeCount = coordinates.length / 2;
  animate = motion;
  initialAnimation = motion && heat === "initial" && nodeCount < WASM_THRESHOLD;
  animateChange = motion && heat === "change";
  dragging = false;
  lastFrame = -Infinity;
  frames = 0;
  // Amortize worker timer delays while still sending intermediate frames.
  batchMs = accelerate ? (motion ? 24 : 48) : 8;

  let layout, chargeWasm;
  if (nodeCount >= WASM_THRESHOLD || accelerate) {
    try {
      const response = await fetch("/workspace/graph-layout.wasm");
      if (!response.ok) throw new Error("Graph layout WASM unavailable");
      const { instance } = await WebAssembly.instantiate(await response.arrayBuffer());
      if (queued !== pending) return;
      if (nodeCount >= WASM_THRESHOLD) layout = wasmLayout(instance.exports, data);
      else chargeWasm = instance.exports;
    } catch { /* The bundled JavaScript solver is available offline. */ }
  }
  if (queued !== pending) return;
  engine = layout || d3Layout(data, chargeWasm);
  pending = undefined;
  if (queued.physics) apply({ type: "physics", physics: queued.physics });
  if (queued.pin) apply(queued.pin);
  if (queued.release) apply({ type: "release" });
  schedule();
}

function apply(data) {
  initialAnimation = false;
  if (data.type === "pin" && data.index >= 0 && data.index < nodeCount) {
    animateChange = false;
    dragging = true;
    engine.pin(data.index, data.x, data.y);
  } else if (data.type === "physics") {
    animateChange = false;
    frames = 0;
    engine.configure(data.physics);
  } else if (data.type === "release" && dragging) {
    dragging = false;
    frames = 0;
    engine.release();
  }
}

function schedule(delay = 0) {
  if (!timer) timer = setTimeout(step, delay);
}

function step() {
  timer = undefined;
  const now = performance.now();
  const outcome = engine.advance(now + (dragging ? 8 : batchMs));
  const done = outcome === 2;
  const large = engine.backend === "wasm" && nodeCount >= LARGE_GRAPH;
  // Cap copy bandwidth and intermediate frames as the coordinate buffer grows.
  const interval = large ? Math.max(100, nodeCount * 8 / 24000) : dragging || animateChange ? 24 : 55;
  // Small graphs can publish each simulation batch. The canvas coalesces
  // snapshots on requestAnimationFrame, even when a batch beats the display.
  const ready = initialAnimation || (!large && animateChange)
    || performance.now() - lastFrame >= interval;
  const showFrame = outcome === 1 && ready && (dragging || (animate && (!large || frames < 8)));
  if (done || showFrame) {
    const coordinates = engine.snapshot();
    self.postMessage({ coordinates, done, revision, backend: engine.backend }, [coordinates.buffer]);
    lastFrame = performance.now();
    frames++;
  }
  if (!done) schedule(animateChange && (!large || showFrame) ? 24 : dragging ? 16 : 0);
}

function wasmLayout(wasm, { coordinates, endpoints, heat, physics }) {
  const configure = ({ repulsion, linkStrength, gravity, settling }) => {
    wasm.layout_configure(repulsion, linkStrength, gravity, settling);
  };
  wasm.layout_allocate(coordinates.length / 2, endpoints.length / 2);
  new Float32Array(wasm.memory.buffer, wasm.layout_coordinates(), coordinates.length).set(coordinates);
  new Uint32Array(wasm.memory.buffer, wasm.layout_endpoints(), endpoints.length).set(endpoints);
  configure(physics);
  wasm.layout_start(heat === "initial" ? 1 : heat === "change" ? 2 : 0);
  const length = coordinates.length;
  return {
    backend: "wasm",
    advance(deadline) {
      // Stop after a bounded amount of work even during a very large tick.
      let outcome;
      do {
        outcome = wasm.layout_step(8192);
      } while (outcome !== 2 && performance.now() < deadline);
      return outcome;
    },
    snapshot() {
      return new Float32Array(wasm.memory.buffer, wasm.layout_coordinates(), length).slice();
    },
    configure(values) {
      configure(values);
      wasm.layout_reheat();
    },
    pin(index, x, y) { wasm.layout_pin(index, x, y); },
    release() { wasm.layout_release(); },
  };
}

function d3Layout({ coordinates, endpoints, heat, physics }, chargeWasm) {
  if (typeof PkmsD3 === "undefined") importScripts("/workspace/d3-force.js");
  const bodies = Array.from({ length: coordinates.length / 2 }, (_, i) => {
    const body = { x: coordinates[i * 2], y: coordinates[i * 2 + 1] };
    if (heat === "change") {
      const angle = i * Math.PI * (3 - Math.sqrt(5));
      body.vx = 2 * Math.cos(angle);
      body.vy = 2 * Math.sin(angle);
    }
    return body;
  });
  const links = Array.from({ length: endpoints.length / 2 }, (_, i) => ({
    source: endpoints[i * 2], target: endpoints[i * 2 + 1],
  }));
  const initial = heat === "initial";
  const simulation = PkmsD3.forceSimulation(bodies, 2).stop()
    .alpha(initial ? 1 : heat === "change" ? .07 : .25)
    .velocityDecay(.25)
    .force("link", PkmsD3.forceLink(links))
    .force("charge", PkmsD3.forceManyBody(chargeWasm))
    .force("center", initial ? PkmsD3.forceCenter().strength(.2) : null)
    .force("x", PkmsD3.forceX())
    .force("y", PkmsD3.forceY())
    .force("collision", PkmsD3.forceCollide(20));
  const configure = ({ repulsion, linkStrength, gravity, settling }) => {
    simulation.force("charge").strength(-repulsion);
    simulation.force("link").strength(linkStrength);
    simulation.force("x").strength(gravity);
    simulation.force("y").strength(gravity);
    simulation.alphaDecay(settling);
  };
  configure(physics);
  const coolingTicks = (base) => Math.min(bodies.length > 10000 ? 260 : 600,
    Math.ceil(base * .016 / simulation.alphaDecay()));
  let pinned;
  let remaining = heat === "change" ? 40 : coolingTicks(initial && bodies.length <= 10000 ? 240 : 100);
  return {
    backend: "d3",
    advance(deadline) {
      const batchEnd = animateChange ? Math.max(0, remaining - 4) : 0;
      do {
        simulation.tick();
        if (!pinned) remaining--;
      } while (!pinned && remaining > batchEnd && performance.now() < deadline);
      return !pinned && remaining <= 0 ? 2 : 1;
    },
    snapshot() {
      const positions = new Float32Array(bodies.length * 2);
      for (let i = 0; i < bodies.length; i++) {
        positions[i * 2] = bodies[i].x;
        positions[i * 2 + 1] = bodies[i].y;
      }
      return positions;
    },
    configure(values) {
      configure(values);
      simulation.alpha(Math.max(simulation.alpha(), .25));
      remaining = coolingTicks(100);
    },
    pin(index, x, y) {
      if (pinned && pinned !== bodies[index]) pinned.fx = pinned.fy = null;
      pinned = bodies[index];
      pinned.fx = x;
      pinned.fy = y;
      simulation.alphaTarget(.22).alpha(Math.max(simulation.alpha(), .22));
    },
    release() {
      pinned.fx = pinned.fy = null;
      pinned = undefined;
      simulation.alphaTarget(0);
      remaining = coolingTicks(100);
    },
  };
}
