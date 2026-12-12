export const LARGE_GRAPH_SIZE = 10_000;

// Powers of two make nearby views share the same world cells. Above this
// zoom, the graph uses individual nodes even in unusually dense regions.
const DETAIL_ZOOM = .85;
const NODE_MARGIN = 30;
const CLUSTER_LINKS = 4;
const adjacencyByLinks = new WeakMap();

export function releaseLargeGraphResources(links) {
  adjacencyByLinks.delete(links);
}

function within(box, area) {
  return box.minX <= area.maxX && box.maxX >= area.minX
    && box.minY <= area.maxY && box.maxY >= area.minY;
}

function viewport(camera, width, height, margin) {
  const x = (width / 2 + margin) / camera.k;
  const y = (height / 2 + margin) / camera.k;
  return { minX: camera.x - x, minY: camera.y - y, maxX: camera.x + x, maxY: camera.y + y };
}

function emptyBox() {
  return { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity };
}

function extend(box, x, y) {
  box.minX = Math.min(box.minX, x);
  box.minY = Math.min(box.minY, y);
  box.maxX = Math.max(box.maxX, x);
  box.maxY = Math.max(box.maxY, y);
}

function segmentIn(area, ax, ay, bx, by) {
  if ((ax < area.minX && bx < area.minX) || (ax > area.maxX && bx > area.maxX)
      || (ay < area.minY && by < area.minY) || (ay > area.maxY && by > area.maxY)) return false;
  const dx = bx - ax, dy = by - ay;
  if (!dx || !dy) return true;
  const left = (area.minX - ax) / dx, right = (area.maxX - ax) / dx;
  const top = (area.minY - ay) / dy, bottom = (area.maxY - ay) / dy;
  return Math.max(0, Math.min(left, right), Math.min(top, bottom))
    <= Math.min(1, Math.max(left, right), Math.max(top, bottom));
}

function indexedLinks(links, count) {
  let adjacency = adjacencyByLinks.get(links);
  if (adjacency?.count !== count) {
    const kinds = Object.entries(links).map(([kind, pairs]) => {
      if (!pairs.length) return { kind, pairs };
      const head = new Int32Array(count).fill(-1);
      const next = new Int32Array(pairs.length);
      for (let i = 0; i < pairs.length; i++) {
        const node = pairs[i];
        next[i] = head[node];
        head[node] = i;
      }
      return { kind, pairs, head, next };
    });
    adjacency = { count, kinds };
    adjacencyByLinks.set(links, adjacency);
  }
  return adjacency.kinds;
}

function detailLinks(links, count, points) {
  const visible = new Set(points);
  const result = {};
  for (const { kind, pairs, head, next } of indexedLinks(links, count)) {
    const edges = [];
    if (head) {
      for (const point of points) {
        for (let at = head[point]; at >= 0; at = next[at]) {
          // Keep the edge anchored to its visible endpoint and emit it once.
          if ((at & 1) && visible.has(pairs[at - 1])) continue;
          const first = at & ~1;
          edges.push(pairs[first], pairs[first + 1]);
        }
      }
    }
    result[kind] = edges;
  }
  return result;
}

export function createLargeGraphView(coordinates, links, detail) {
  const count = coordinates.length / 2;
  const x = (point) => typeof point === "number" ? coordinates[point * 2] : point.x;
  const y = (point) => typeof point === "number" ? coordinates[point * 2 + 1] : point.y;
  const bounds = emptyBox();
  for (let i = 0; i < count; i++) extend(bounds, x(i), y(i));
  const span = Math.max(bounds.maxX - bounds.minX, bounds.maxY - bounds.minY, 1);
  // Keep the detail grid sparse, while making every overview cell a union of
  // finer cells. The origin stays fixed for the duration of a layout snapshot.
  const rawStep = 2 ** Math.ceil(Math.log2(Math.max(32, span / 256)));
  const levels = new Map();
  let latest;

  // Build the fine grid once. Aggregate only the part near the viewport
  // so zooming into one region never builds a million small clusters.
  const fine = createLevel(rawStep, null);
  function createLevel(step, region) {
    const aggregate = Boolean(region);
    const cells = new Map();
    const columns = Math.floor((bounds.maxX - bounds.minX) / step) + 1;
    const column = (at) => Math.floor((at - bounds.minX) / step);
    const row = (at) => Math.floor((at - bounds.minY) / step);
    const key = (i, j) => i + j * columns;
    let representatives = aggregate ? new Int32Array(count).fill(-1) : null;
    const clusters = [];
    const members = [];
    function add(i) {
      const px = x(i), py = y(i);
      if (aggregate) members.push(i);
      const ix = column(px), iy = row(py);
      const cellKey = key(ix, iy);
      let cell = cells.get(cellKey);
      if (!cell) {
        cell = { ix, iy, points: [], cluster: null };
        cells.set(cellKey, cell);
      }
      if (!aggregate || detail?.has(i)) {
        cell.points.push(i);
        if (aggregate) representatives[i] = i;
        return;
      }
      if (!cell.cluster) {
        cell.cluster = { x: 0, y: 0, count: 0, representative: i, size: step, id: count + clusters.length };
        clusters.push(cell.cluster);
      }
      cell.cluster.x += px;
      cell.cluster.y += py;
      cell.cluster.count++;
      representatives[i] = cell.cluster.id;
    }
    if (aggregate) fine.query(region, add);
    else for (let i = 0; i < count; i++) add(i);
    for (const cell of cells.values()) {
      const cluster = cell.cluster;
      if (!cluster) continue;
      cluster.x /= cluster.count;
      cluster.y /= cluster.count;
      if (cluster.count === 1) {
        cell.points.push(cluster.representative);
        representatives[cluster.representative] = cluster.representative;
      } else cell.points.push(cluster);
    }

    function query(area, visit) {
      const minI = Math.max(0, column(area.minX));
      const maxI = Math.min(columns - 1, column(area.maxX));
      const minJ = Math.max(0, row(area.minY));
      const maxJ = Math.min(row(bounds.maxY), row(area.maxY));
      if (minI > maxI || minJ > maxJ) return;
      if ((maxI - minI + 1) * (maxJ - minJ + 1) > cells.size) {
        for (const cell of cells.values()) {
          if (cell.ix >= minI && cell.ix <= maxI && cell.iy >= minJ && cell.iy <= maxJ) {
            for (const point of cell.points) visit(point);
          }
        }
      } else {
        for (let j = minJ; j <= maxJ; j++) {
          for (let i = minI; i <= maxI; i++) {
            const cell = cells.get(key(i, j));
            if (cell) for (const point of cell.points) visit(point);
          }
        }
      }
    }

    let linkBuckets;
    function linksIn(area, points) {
      if (!aggregate) return detailLinks(links, count, points);
      if (!linkBuckets) {
        // Group edges by midpoint. Keep the enclosing bounds of each bucket
        // so links crossing the viewport survive even with both ends outside.
        linkBuckets = indexedLinks(links, count).map(({kind, pairs, head, next}) => {
          const buckets = new Map();
          const weights = new Map();
          const total = count + clusters.length;
          const linkStep = Math.max(step, span / 32);
          function bucketLink(a, b) {
            const ax = x(a), ay = y(a), bx = x(b), by = y(b);
            const midpointX = Math.floor(((ax + bx) / 2 - bounds.minX) / linkStep);
            const midpointY = Math.floor(((ay + by) / 2 - bounds.minY) / linkStep);
            const midpointKey = midpointX + midpointY * 64;
            let bucket = buckets.get(midpointKey);
            if (!bucket) {
              bucket = { ...emptyBox(), pairs: [] };
              buckets.set(midpointKey, bucket);
            }
            extend(bucket, ax, ay);
            extend(bucket, bx, by);
            bucket.pairs.push(a, b);
          }
          function include(source, target) {
            const a = representatives[source];
            const b = representatives[target];
            if (a < count && b < count) bucketLink(a, b);
            else if (a !== b) {
              const pair = Math.min(a, b) * total + Math.max(a, b);
              weights.set(pair, (weights.get(pair) ?? 0) + 1);
            }
          }
          if (members.length > count / 4) {
            for (let i = 0; i < pairs.length; i += 2) {
              if (representatives[pairs[i]] >= 0 && representatives[pairs[i + 1]] >= 0) {
                include(pairs[i], pairs[i + 1]);
              }
            }
          } else if (head) {
            for (const node of members) {
              for (let at = head[node]; at >= 0; at = next[at]) {
                if (!(at & 1) && representatives[pairs[at + 1]] >= 0) include(node, pairs[at + 1]);
              }
            }
          }
          if (weights.size) {
            // Each cluster shows its strongest connections. This keeps dense
            // overviews legible and bounds drawing work by visible clusters.
            const strongest = new Array(clusters.length);
            function retain(id, pair, weight) {
              if (id < count) return;
              const best = strongest[id - count] ??= [];
              let at = best.length;
              while (at > 0) {
                const other = best[at - 1];
                const comparison = weights.get(other);
                if (comparison > weight || (comparison === weight && other < pair)) break;
                at--;
              }
              if (at === CLUSTER_LINKS) return;
              best.splice(at, 0, pair);
              if (best.length > CLUSTER_LINKS) best.pop();
            }
            for (const [pair, weight] of weights) {
              retain(Math.floor(pair / total), pair, weight);
              retain(pair % total, pair, weight);
            }
            const shown = new Set(strongest.flat());
            const point = (id) => id < count ? id : clusters[id - count];
            for (const pair of shown) bucketLink(point(Math.floor(pair / total)), point(pair % total));
          }
          return [kind, buckets];
        });
        representatives = null;
        members.length = 0;
      }
      const result = {};
      for (const [kind, buckets] of linkBuckets) {
        const visible = [];
        for (const bucket of buckets.values()) {
          if (!within(bucket, area)) continue;
          for (let i = 0; i < bucket.pairs.length; i += 2) {
            const a = bucket.pairs[i], b = bucket.pairs[i + 1];
            if (segmentIn(area, x(a), y(a), x(b), y(b))) visible.push(a, b);
          }
        }
        result[kind] = visible;
      }
      return result;
    }

    return { region, query, linksIn };
  }

  function atZoom(camera, width, height) {
    if (camera.k >= DETAIL_ZOOM) return fine;
    const step = 2 ** Math.ceil(Math.log2(24 / camera.k));
    const area = viewport(camera, width, height, NODE_MARGIN + step * camera.k);
    let level = levels.get(step);
    const region = level?.region;
    if (!region || area.minX < region.minX || area.maxX > region.maxX
        || area.minY < region.minY || area.maxY > region.maxY) {
      const margin = Math.max(width, height) / 4 + NODE_MARGIN + step * camera.k;
      level = createLevel(step, viewport(camera, width, height, margin));
    }
    levels.delete(step);
    levels.set(step, level);
    if (levels.size > 3) levels.delete(levels.keys().next().value);
    return level;
  }

  function view(camera, width, height) {
    if (latest?.x === camera.x && latest.y === camera.y && latest.k === camera.k
        && latest.width === width && latest.height === height) return latest.result;
    const area = viewport(camera, width, height, NODE_MARGIN);
    const current = atZoom(camera, width, height);
    const points = [];
    current.query(area, (point) => {
      const px = x(point), py = y(point);
      if (px >= area.minX && px <= area.maxX && py >= area.minY && py <= area.maxY) points.push(point);
    });
    const result = { points, links: current.linksIn(viewport(camera, width, height, 0), points) };
    latest = { ...camera, width, height, result };
    return result;
  }

  function hit(camera, width, height, screenX, screenY, radius) {
    const k = camera.k;
    const px = camera.x + (screenX - width / 2) / k;
    const py = camera.y + (screenY - height / 2) / k;
    const margin = NODE_MARGIN / k;
    let closest = -1, distance = Infinity;
    atZoom(camera, width, height).query({ minX: px - margin, minY: py - margin, maxX: px + margin, maxY: py + margin }, (point) => {
      const delta = Math.hypot((px - x(point)) * k, (py - y(point)) * k);
      if (delta <= radius(point) + 5 && (delta < distance
          || (delta === distance && typeof point === "number" && (typeof closest !== "number" || point < closest)))) {
        closest = point;
        distance = delta;
      }
    });
    return closest;
  }

  return { view, hit, bounds };
}

function makeProgram(gl) {
  function compile(type, source) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      gl.deleteShader(shader);
      throw new Error("Cannot compile graph shader");
    }
    return shader;
  }
  const program = gl.createProgram();
  const shaders = [];
  try {
    shaders.push(compile(gl.VERTEX_SHADER, `#version 300 es
      layout(location = 0) in vec3 point;
      layout(location = 1) in vec4 color;
      uniform vec2 viewport;
      uniform float ratio;
      out vec4 fill;
      out float hole;
      void main() {
        vec2 screen = point.xy / viewport * 2.0 - 1.0;
        gl_Position = vec4(screen.x, -screen.y, 0.0, 1.0);
        gl_PointSize = (abs(point.z) * 2.0 + 1.0) * ratio;
        hole = point.z < 0.0 ? 0.5 - 2.0 / (abs(point.z) * 2.0 + 1.0) : 0.0;
        fill = color;
      }`));
    shaders.push(compile(gl.FRAGMENT_SHADER, `#version 300 es
      precision mediump float;
      in vec4 fill;
      in float hole;
      uniform bool circles;
      out vec4 pixel;
      void main() {
        float alpha = fill.a;
        if (circles) {
          float distance = length(gl_PointCoord - 0.5);
          float edge = fwidth(distance);
          alpha *= 1.0 - smoothstep(0.5 - edge, 0.5, distance);
          if (hole > 0.0) alpha *= smoothstep(hole - edge, hole, distance);
        }
        pixel = vec4(fill.rgb, alpha);
      }`));
    for (const shader of shaders) gl.attachShader(program, shader);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error("Cannot link graph shaders");
    return program;
  } catch (error) {
    gl.deleteProgram(program);
    throw error;
  } finally {
    for (const shader of shaders) gl.deleteShader(shader);
  }
}

function createGpuPainter(gl, ctx) {
  const program = makeProgram(gl);
  const buffer = gl.createBuffer();
  const viewportLocation = gl.getUniformLocation(program, "viewport");
  const ratioLocation = gl.getUniformLocation(program, "ratio");
  const circlesLocation = gl.getUniformLocation(program, "circles");
  const maxLineWidth = gl.getParameter(gl.ALIASED_LINE_WIDTH_RANGE)[1];
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 28, 0);
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 4, gl.FLOAT, false, 28, 12);
  gl.enable(gl.BLEND);
  gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  gl.clearColor(0, 0, 0, 0);
  let lines = new Float32Array(4096);
  let circles = new Float32Array(4096);
  let lineEnd = 0, circleEnd = 0;
  let previousColor, colorValue;
  const colors = new Map();

  function colorChannels(color) {
    if (color === previousColor) return colorValue;
    let channels = colors.get(color);
    if (!channels) {
      // Canvas normalizes the degree palette and group HSL to sRGB hex.
      ctx.fillStyle = color;
      const rgb = Number.parseInt(ctx.fillStyle.slice(1), 16);
      channels = [(rgb >> 16 & 255) / 255, (rgb >> 8 & 255) / 255, (rgb & 255) / 255];
      colors.set(color, channels);
    }
    previousColor = color;
    colorValue = channels;
    return channels;
  }

  function grow(storage) {
    const larger = new Float32Array(storage.length * 2);
    larger.set(storage);
    return larger;
  }

  function vertex(target, at, x, y, radius, channels, alpha) {
    target[at] = x;
    target[at + 1] = y;
    target[at + 2] = radius;
    target[at + 3] = channels[0];
    target[at + 4] = channels[1];
    target[at + 5] = channels[2];
    target[at + 6] = alpha;
  }

  function segment(x, y, u, v, color, alpha) {
    if (lineEnd + 14 > lines.length) lines = grow(lines);
    const channels = colorChannels(color);
    vertex(lines, lineEnd, x, y, 0, channels, alpha);
    vertex(lines, lineEnd + 7, u, v, 0, channels, alpha);
    lineEnd += 14;
  }

  // Clip before generating dashes; a link can span thousands of pixels at
  // maximum zoom even when only a short portion is visible.
  function dashedLine(x, y, u, v, color, alpha, width, height) {
    const dx = u - x, dy = v - y;
    const length = Math.hypot(dx, dy);
    if (length === 0) return;
    let start = 0, end = 1;
    if (dx) {
      const first = -x / dx, last = (width - x) / dx;
      start = Math.max(start, Math.min(first, last));
      end = Math.min(end, Math.max(first, last));
    }
    if (dy) {
      const first = -y / dy, last = (height - y) / dy;
      start = Math.max(start, Math.min(first, last));
      end = Math.min(end, Math.max(first, last));
    }
    if (end < start) return;
    for (let at = Math.floor(start * length / 8) * 8; at < end * length; at += 8) {
      const a = Math.max(at / length, start), b = Math.min((at + 5) / length, end);
      if (a < b) segment(x + dx * a, y + dy * a, x + dx * b, y + dy * b, color, alpha);
    }
  }

  return {
    begin(width, height, ratio) {
      lineEnd = circleEnd = 0;
      gl.viewport(0, 0, gl.canvas.width, gl.canvas.height);
      gl.uniform2f(viewportLocation, width, height);
      gl.uniform1f(ratioLocation, ratio);
      gl.lineWidth(Math.min(maxLineWidth, ratio));
      gl.clear(gl.COLOR_BUFFER_BIT);
    },
    line(x, y, u, v, color, alpha, dashed, width, height) {
      if (dashed) dashedLine(x, y, u, v, color, alpha, width, height);
      else segment(x, y, u, v, color, alpha);
    },
    circle(x, y, radius, color, alpha, ring) {
      if (circleEnd + 7 > circles.length) circles = grow(circles);
      vertex(circles, circleEnd, x, y, ring ? -radius : radius, colorChannels(color), alpha);
      circleEnd += 7;
    },
    flush() {
      if (lineEnd) {
        gl.uniform1i(circlesLocation, 0);
        gl.bufferData(gl.ARRAY_BUFFER, lines, gl.STREAM_DRAW, 0, lineEnd);
        gl.drawArrays(gl.LINES, 0, lineEnd / 7);
      }
      if (circleEnd) {
        gl.uniform1i(circlesLocation, 1);
        gl.bufferData(gl.ARRAY_BUFFER, circles, gl.STREAM_DRAW, 0, circleEnd);
        gl.drawArrays(gl.POINTS, 0, circleEnd / 7);
      }
    },
    destroy() {
      gl.deleteProgram(program);
      gl.deleteBuffer(buffer);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}

function createCanvasPainter(ctx) {
  const lines = new Map(), circles = new Map();
  function batch(batches, color, alpha, dashed) {
    const key = color + "|" + alpha + "|" + dashed;
    let style = batches.get(key);
    if (!style) {
      style = { color, alpha, dashed, paths: [], count: 0 };
      batches.set(key, style);
    }
    // Keep individual Canvas paths small even if many segments share a style.
    if (style.count++ % 512 === 0) style.paths.push(new Path2D());
    return style.paths.at(-1);
  }
  return {
    begin() {
      lines.clear();
      circles.clear();
    },
    line(x, y, u, v, color, alpha, dashed) {
      const path = batch(lines, color, alpha, dashed);
      path.moveTo(x, y);
      path.lineTo(u, v);
    },
    circle(x, y, radius, color, alpha, ring) {
      const path = batch(circles, color, alpha, false);
      path.moveTo(x + radius, y);
      path.arc(x, y, radius, 0, Math.PI * 2);
      if (ring) {
        path.moveTo(x + radius - 2, y);
        path.arc(x, y, radius - 2, 0, Math.PI * 2, true);
      }
    },
    flush() {
      ctx.lineWidth = 1;
      for (const { color, alpha, dashed, paths } of lines.values()) {
        ctx.globalAlpha = alpha;
        ctx.strokeStyle = color;
        ctx.setLineDash(dashed ? [5, 3] : []);
        for (const path of paths) ctx.stroke(path);
      }
      ctx.setLineDash([]);
      for (const { color, alpha, paths } of circles.values()) {
        ctx.globalAlpha = alpha;
        ctx.fillStyle = color;
        for (const path of paths) ctx.fill(path);
      }
      ctx.globalAlpha = 1;
    },
  };
}

export function createGraphPainter(canvas, ctx, onChange, preferGpu = true) {
  const fallback = createCanvasPainter(ctx);
  const surface = preferGpu ? document.createElement("canvas") : null;
  let width, height, gpu, gl, disposed = false;

  function activate() {
    try {
      if (gl) gpu = createGpuPainter(gl, ctx);
    } catch { /* Shader compilation can fail on an otherwise available context. */ }
    if (surface) surface.hidden = !gpu;
    if (!gpu) gl?.getExtension("WEBGL_lose_context")?.loseContext();
  }

  if (surface) {
    try { gl = surface.getContext("webgl2", { antialias: true }); } catch { /* Use Canvas 2D. */ }
    activate();
    if (gpu) {
      surface.setAttribute("aria-hidden", "true");
      Object.assign(surface.style, { position: "absolute", inset: "0", width: "100%", height: "100%", pointerEvents: "none" });
      canvas.before(surface);
      surface.addEventListener("webglcontextlost", (event) => {
        if (disposed) return;
        event.preventDefault();
        gpu = undefined;
        surface.hidden = true;
        onChange?.();
      });
      surface.addEventListener("webglcontextrestored", () => {
        if (disposed) return;
        activate();
        onChange?.();
      });
    }
  }
  const position = canvas.style.position;
  if (gpu) canvas.style.position = "relative";
  return {
    get backend() { return gpu ? "webgl2" : "canvas2d"; },
    get surface() { return gpu ? surface : canvas; },
    begin(w, h, ratio) {
      width = w;
      height = h;
      if (gpu) {
        const pixelsX = Math.round(w * ratio), pixelsY = Math.round(h * ratio);
        if (surface.width !== pixelsX) surface.width = pixelsX;
        if (surface.height !== pixelsY) surface.height = pixelsY;
      }
      (gpu ?? fallback).begin(w, h, ratio);
    },
    line(x, y, u, v, color, alpha, dashed = false) {
      (gpu ?? fallback).line(x, y, u, v, color, alpha, dashed, width, height);
    },
    circle(x, y, radius, color, alpha, ring = false) {
      (gpu ?? fallback).circle(x, y, radius, color, alpha, ring);
    },
    flush() { (gpu ?? fallback).flush(); },
    destroy() {
      disposed = true;
      gpu?.destroy();
      surface?.remove();
      canvas.style.position = position;
    },
  };
}
