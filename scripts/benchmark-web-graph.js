// Standalone Chromium fixture driven by benchmark-web-graph.py.
const width = 1200;
const height = 720;
const frames = Number(new URLSearchParams(location.search).get("frames"));
const physics = { repulsion: 910, linkStrength: .06, gravity: .01, settling: .016 };

function fixture(size) {
  const coordinates = new Float32Array(size * 2);
  const endpoints = new Int32Array(size * 10);
  const offsets = [1, 2, 7, 23, Math.max(31, Math.floor(size / 23))];
  const goldenAngle = Math.PI * (3 - Math.sqrt(5));
  for (let i = 0; i < size; i++) {
    const radius = 16 * Math.sqrt(i + 1);
    coordinates[2 * i] = radius * Math.cos(i * goldenAngle);
    coordinates[2 * i + 1] = radius * Math.sin(i * goldenAngle);
    for (let j = 0; j < offsets.length; j++) {
      endpoints[10 * i + 2 * j] = i;
      endpoints[10 * i + 2 * j + 1] = (i + offsets[j]) % size;
    }
  }
  return { coordinates, endpoints };
}

async function settle({ coordinates, endpoints }, backend) {
  const start = performance.now();
  const worker = new Worker("/workspace/graph-worker.js");
  let firstMs;
  let snapshots = 0;
  try {
    return await new Promise((resolve, reject) => {
      worker.onerror = (event) => reject(new Error(event.message || "Layout worker failed"));
      worker.onmessage = ({ data }) => {
        const elapsed = performance.now() - start;
        if (data.backend !== backend || data.revision !== 1) {
          reject(new Error(`Unexpected layout snapshot: ${data.backend} revision ${data.revision}`));
          return;
        }
        firstMs ??= elapsed;
        snapshots++;
        if (!data.done) return;
        if (!(data.coordinates instanceof Float32Array)
            || data.coordinates.length !== coordinates.length || !data.coordinates.every(Number.isFinite)) {
          reject(new Error("Layout returned missing or non-finite coordinates"));
          return;
        }
        if (!data.coordinates.some((value, i) => value !== coordinates[i])) {
          reject(new Error("Layout did not move any nodes"));
          return;
        }
        resolve({ coordinates: data.coordinates, firstMs, settledMs: elapsed, snapshots });
      };
      worker.postMessage({ type: "layout", revision: 1, coordinates, endpoints, motion: true,
        heat: "initial", physics });
    });
  } finally {
    worker.terminate();
  }
}

function fit({ minX, minY, maxX, maxY }) {
  return { x: (minX + maxX) / 2, y: (minY + maxY) / 2,
    k: Math.min(2, (width - 180) / Math.max(maxX - minX, 35), (height - 180) / Math.max(maxY - minY, 35)) };
}

function paint(painter, view, coordinates, camera) {
  if (painter.backend === "canvas2d") painter.surface.getContext("2d").clearRect(0, 0, width, height);
  const visible = view.view(camera, width, height);
  const x = (point) => width / 2 + ((typeof point === "number" ? coordinates[point * 2] : point.x) - camera.x) * camera.k;
  const y = (point) => height / 2 + ((typeof point === "number" ? coordinates[point * 2 + 1] : point.y) - camera.y) * camera.k;
  painter.begin(width, height, 1);
  const edges = visible.links.ordinary;
  for (let i = 0; i < edges.length; i += 2) {
    const a = edges[i], b = edges[i + 1];
    painter.line(x(a), y(a), x(b), y(b), "#345678", .65);
  }
  for (const point of visible.points) {
    const radius = typeof point === "number" ? 2 : Math.max(3, Math.min(12, Math.sqrt(point.count)));
    painter.circle(x(point), y(point), radius, "#396eaa", 1);
  }
  painter.flush();
  return visible;
}

function percentile(samples, ratio) {
  return [...samples].sort((a, b) => a - b)[Math.ceil(samples.length * ratio) - 1];
}

function pixels(canvas) {
  const probe = document.createElement("canvas");
  probe.width = probe.height = 64;
  const ctx = probe.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(canvas, 0, 0, probe.width, probe.height);
  const bytes = ctx.getImageData(0, 0, probe.width, probe.height).data;
  let nonTransparent = 0;
  for (let i = 3; i < bytes.length; i += 4) nonTransparent += Number(bytes[i] > 0);
  return nonTransparent;
}

async function measureRender({ createGraphPainter, createLargeGraphView }, coordinates, endpoints, preferGPU) {
  const host = document.createElement("div");
  host.style.position = "relative";
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  host.append(canvas);
  document.body.append(host);
  const painter = createGraphPainter(canvas, canvas.getContext("2d"), undefined, preferGPU);
  try {
    if (!preferGPU && painter.backend !== "canvas2d") throw new Error("Cannot force Canvas 2D");
    const prepareStart = performance.now();
    const view = createLargeGraphView(coordinates, {
      ordinary: endpoints, containment: [], citation: [], bibliography: [],
    });
    const camera = fit(view.bounds);
    const prepareMs = performance.now() - prepareStart;
    const start = performance.now();
    const overview = paint(painter, view, coordinates, camera);
    const fitSubmitMs = performance.now() - start;
    const surface = painter.surface;
    const paintedPixels = pixels(surface);
    if (!overview.points.length || !overview.links.ordinary.length || !paintedPixels) {
      throw new Error(`${painter.backend} did not paint the overview`);
    }

    // At this zoom, node zero should be emitted individually at viewport center.
    const detail = { x: coordinates[0], y: coordinates[1], k: 2 };
    const zoom = paint(painter, view, coordinates, detail);
    const hit = view.hit(detail, width, height, width / 2, height / 2, () => 2);
    if (!zoom.points.includes(0) || hit !== 0) throw new Error("Zoom did not expose selectable node zero");
    const submit = [];
    const timestamps = [];
    for (let i = 0; i < frames; i++) {
      timestamps.push(await new Promise(requestAnimationFrame));
      const progress = (1 - Math.cos(i * 2 * Math.PI / (frames - 1))) / 2;
      const frameCamera = {
        x: camera.x + progress * (detail.x - camera.x),
        y: camera.y + progress * (detail.y - camera.y),
        k: camera.k * (detail.k / camera.k) ** progress,
      };
      const before = performance.now();
      paint(painter, view, coordinates, frameCamera);
      submit.push(performance.now() - before);
    }
    timestamps.push(await new Promise(requestAnimationFrame));
    const cadence = timestamps.slice(1).map((time, i) => time - timestamps[i]);
    const gl = painter.backend === "webgl2" ? surface.getContext("webgl2") : null;
    const debug = gl?.getExtension("WEBGL_debug_renderer_info");
    return {
      backend: painter.backend,
      gpu: debug ? gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) : undefined,
      prepare_ms: prepareMs,
      fit_submit_ms: fitSubmitMs,
      fit_points: overview.points.length,
      fit_clusters: overview.points.filter((point) => typeof point !== "number").length,
      fit_edges: overview.links.ordinary.length / 2,
      fit_coverage_64px: paintedPixels,
      zoom_points: zoom.points.length,
      zoom_hit: hit,
      frames,
      submit_ms_p50: percentile(submit, .5),
      submit_ms_p95: percentile(submit, .95),
      frame_ms_p50: percentile(cadence, .5),
      frame_ms_p95: percentile(cadence, .95),
    };
  } finally {
    painter.destroy();
    host.remove();
  }
}

async function run() {
  const renderer = await import("/workspace/graph-renderer.js");
  const query = new URLSearchParams(location.search);
  const nodes = Number(query.get("size"));
  const backend = query.get("layout");
  const data = fixture(nodes);
  const layout = await settle(data, backend);
  const primary = await measureRender(renderer, layout.coordinates, data.endpoints, true);
  const fallback = primary.backend === "webgl2"
    ? await measureRender(renderer, layout.coordinates, data.endpoints, false) : undefined;
  return {
    browser: navigator.userAgent,
    nodes,
    edges: data.endpoints.length / 2,
    layout: { backend, first_ms: layout.firstMs, settled_ms: layout.settledMs, snapshots: layout.snapshots },
    render: { primary, fallback },
  };
}

let result;
try {
  result = await run();
} catch (error) {
  result = { error: error.stack || String(error) };
}
await fetch("/result", { method: "POST", headers: { "Content-Type": "application/json" },
  body: JSON.stringify(result) });
