importScripts("/workspace/d3-force.js");

let bodies, simulation, animate, animateChange, pinned, remaining, timer, revision;
let lastFrame = 0;

self.onmessage = ({ data }) => {
  if (data.type === "layout") {
    initialize(data);
  } else if (data.type === "pin") {
    animateChange = false;
    pinned = bodies[data.index];
    pinned.fx = data.x;
    pinned.fy = data.y;
    simulation.alphaTarget(.22).alpha(Math.max(simulation.alpha(), .22));
  } else if (data.type === "physics") {
    animateChange = false;
    configurePhysics(data.physics);
    simulation.alpha(Math.max(simulation.alpha(), .25));
    remaining = coolingTicks(100);
  } else if (data.type === "release" && pinned) {
    pinned.fx = pinned.fy = null;
    pinned = undefined;
    simulation.alphaTarget(0);
    remaining = coolingTicks(100);
  }
  revision = data.revision;
  if (!timer) timer = setTimeout(step);
};

function initialize({ coordinates, endpoints, motion, heat, physics }) {
  bodies = Array.from({ length: coordinates.length / 2 }, (_, i) => {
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
  animate = motion;
  animateChange = motion && heat === "change";
  pinned = undefined;
  simulation = PkmsD3.forceSimulation(bodies, 2).stop()
    .alpha(initial ? 1 : heat === "change" ? .07 : .25)
    .velocityDecay(.25)
    .force("link", PkmsD3.forceLink(links))
    .force("charge", PkmsD3.forceManyBody())
    .force("center", initial ? PkmsD3.forceCenter().strength(.2) : null)
    .force("x", PkmsD3.forceX())
    .force("y", PkmsD3.forceY())
    .force("collision", PkmsD3.forceCollide(20));
  configurePhysics(physics);
  const baseTicks = initial && bodies.length <= 10000 ? 240 : 100;
  remaining = heat === "change" ? 40 : coolingTicks(baseTicks);
}

function configurePhysics({ repulsion, linkStrength, gravity, settling }) {
  simulation.force("charge").strength(-repulsion);
  simulation.force("link").strength(linkStrength);
  simulation.force("x").strength(gravity);
  simulation.force("y").strength(gravity);
  simulation.alphaDecay(settling);
}

function coolingTicks(base) {
  const limit = bodies.length > 10000 ? 260 : 600;
  return Math.min(limit, Math.ceil(base * .016 / simulation.alphaDecay()));
}

function step() {
  timer = undefined;
  // Yield between batches so drag messages can reach an active simulation.
  const deadline = performance.now() + 8;
  // Give the canvas time to show the nudge before the short layout settles.
  const batchEnd = animateChange ? Math.max(0, remaining - 4) : 0;
  do {
    simulation.tick();
    if (!pinned) remaining--;
  } while (!pinned && remaining > batchEnd && performance.now() < deadline);

  const done = !pinned && remaining <= 0;
  const interval = pinned ? 24 : 55;
  if (done || animateChange || ((pinned || animate) && performance.now() - lastFrame >= interval)) {
    const coordinates = new Float32Array(bodies.length * 2);
    for (let i = 0; i < bodies.length; i++) {
      coordinates[i * 2] = bodies[i].x;
      coordinates[i * 2 + 1] = bodies[i].y;
    }
    self.postMessage({ coordinates, done, revision }, [coordinates.buffer]);
    lastFrame = performance.now();
  }
  if (!done) timer = setTimeout(step, animateChange ? 24 : pinned ? 16 : 0);
}
