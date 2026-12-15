import { createGraphPainter, createLargeGraphView, LARGE_GRAPH_SIZE, releaseLargeGraphResources } from "./graph-renderer.js";

const SETTINGS_KEY = "pkms-graph-settings";
const SETTINGS_URL = "/workspace/graph-settings";
const DARK_DEGREES = ["#bf616a", "#65737e", "#ecbe7b", "#a3be8c", "#46d9ff", "#8fa1b3", "#c678dd", "#b48ead", "#d08770"];
const LIGHT_DEGREES = ["#9b4552", "#66737f", "#946509", "#567541", "#16718b", "#476a84", "#9f4db6", "#7e5489", "#a95338"];
const LEGACY_LINK_COLORS = new Map([
  ["gray", ["#687583", "#a4aebb"]],
  ["blue", ["#285ea8", "#82b5ff"]],
  ["teal", ["#087a76", "#60cfbf"]],
  ["green", ["#4d752f", "#a7ca83"]],
  ["orange", ["#a8561b", "#efac74"]],
  ["pink", ["#a33f69", "#f19dc1"]],
  ["violet", ["#7944a6", "#bfa0eb"]],
]);
const LINK_DEFAULTS = {
  ordinary: ["#8a95a3", "#4f5b66"],
  citation: ["#06035c", "#06035c"],
  bibliography: ["#966224", "#dfad72"],
};
const LINK_COLOR_KEYS = { ordinary: "ordinaryColor", citation: "indexColor", bibliography: "bibliographyColor" };
// Leave part of the one-second opening target for projection and painting.
const INITIAL_SEARCH_MS = 700;
const GOLDEN_ANGLE = Math.PI * (3 - Math.sqrt(5));
const labelSegments = typeof Intl.Segmenter === "function" ? new Intl.Segmenter() : null;

function truncateLabel(title, limit) {
  if (title.length <= limit) return title;
  if (!labelSegments) {
    const characters = Array.from(title);
    return characters.length > limit ? characters.slice(0, limit).join("") + "..." : title;
  }
  let count = 0;
  for (const { index } of labelSegments.segment(title)) {
    if (count++ === limit) return title.slice(0, index) + "...";
  }
  return title;
}

function browserSettings() {
  try {
    const saved = JSON.parse(localStorage.getItem(SETTINGS_KEY));
    return saved && typeof saved === "object" && !Array.isArray(saved) ? saved : {};
  } catch { return {}; }
}

async function updateSharedSettings(preferences, initialize = false) {
  const response = await fetch(SETTINGS_URL, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ preferences, initialize }),
  });
  if (!response.ok) throw new Error(await response.text());
  return response.json();
}

async function graphSettings() {
  const legacy = browserSettings();
  try {
    const response = await fetch(SETTINGS_URL);
    if (!response.ok) return { preferences: legacy };
    const { preferences, importLocal } = await response.json();
    if (preferences) return { preferences, shared: true };
    const initial = importLocal && Object.keys(legacy).length
      ? await updateSharedSettings(legacy, true)
      : {};
    return { preferences: initial, shared: true };
  } catch {
    return { preferences: legacy };
  }
}

function changedSettings(previous, current) {
  return Object.fromEntries(Object.entries(current).flatMap(([key, value]) => {
    if (JSON.stringify(value) === JSON.stringify(previous[key])) return [];
    if (!value || typeof value !== "object") return [[key, value]];
    const changed = Object.entries(value).filter(([name, entry]) => entry !== previous[key]?.[name]);
    return [[key, Object.fromEntries(changed)]];
  }));
}

function parseRgb(value) {
  const text = value.trim();
  if (/^#?[\da-f]{6}$/i.test(text)) return "#" + text.replace(/^#/, "").toLowerCase();
  const rgb = /^(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})$/.exec(text.replace(/^rgb\(\s*(.*?)\s*\)$/i, "$1"));
  if (!rgb) return null;
  const channels = rgb.slice(1).map(Number);
  return channels.every((value) => value <= 255)
    ? "#" + channels.map((value) => value.toString(16).padStart(2, "0")).join("") : null;
}

function project(data, preferences, previous, source, physics) {
  const deadline = previous ? Infinity : performance.now() + INITIAL_SEARCH_MS;
  const useIndex = preferences.indexLinks !== false;
  const showBibliography = useIndex && preferences.bibliography;
  const nodes = [];
  const byId = new Map();
  const original = new Int32Array(data.nodes.length).fill(-1);
  for (const [index, node] of data.nodes.entries()) {
    if ((source && node.source !== source)
        || (node.daily && !preferences.dailies) || (node.parent && preferences.notesOnly)
        || (!useIndex && node.index_only)
        || (useIndex && node.bibliography_only && !showBibliography)) continue;
    original[index] = nodes.length;
    byId.set(node.id, nodes.length);
    nodes.push(!useIndex && node.unindexed_title !== undefined
      ? { ...node, title: node.unindexed_title } : node);
  }
  if (preferences.notesOnly) {
    for (const [index, node] of data.nodes.entries()) {
      if (node.parent) original[index] = byId.get(node.parent) ?? -1;
    }
  }

  const pairs = new Int32Array(data.edges.length * 2);
  let used = 0;
  const links = { ordinary: [], containment: [], citation: [], bibliography: [] };
  const seen = new Set();
  const typedPairs = new Set();
  for (const edge of data.edges) {
    if ((edge.kind === "citation" && useIndex) || (edge.kind === "bibliography" && showBibliography)) {
      typedPairs.add(edge.source * data.nodes.length + edge.target);
    }
  }
  const degree = new Uint32Array(nodes.length);
  // The server already deduplicates directed links. Collapsing headings
  // onto their parents can introduce new duplicates.
  const ordinaryPairs = preferences.notesOnly ? new Set() : null;
  for (const edge of data.edges) {
    if ((edge.kind === "citation" && !useIndex) || (edge.kind === "bibliography" && !showBibliography)) continue;
    const a = original[edge.source], b = original[edge.target];
    if (a < 0 || b < 0 || (a === b && (edge.containment || edge.source !== edge.target))) continue;
    const pair = Math.min(a, b) * nodes.length + Math.max(a, b);
    if (edge.kind === "citation" || edge.kind === "bibliography") {
      links[edge.kind].push(a, b);
    } else if (edge.containment) {
      links.containment.push(a, b);
    } else if (!typedPairs.has(edge.source * data.nodes.length + edge.target)) {
      const direction = a * nodes.length + b;
      if (!ordinaryPairs?.has(direction)) {
        ordinaryPairs?.add(direction);
        links.ordinary.push(a, b);
      }
    }
    if (seen.has(pair)) continue;
    seen.add(pair);
    pairs[used++] = a;
    pairs[used++] = b;
    degree[a]++;
    if (a !== b) degree[b]++;
  }

  const coordinates = new Float32Array(nodes.length * 2);
  const endpoints = used === pairs.length ? pairs : pairs.slice(0, used);
  const scene = { nodes, byId, degree, coordinates, endpoints, links };
  if (!previous && nodes.length < LARGE_GRAPH_SIZE) {
    placeInitialNodes(scene, physics, deadline);
    return scene;
  }
  const added = new Set();
  for (const [index, node] of nodes.entries()) {
    const from = previous?.byId.get(node.id);
    if (from !== undefined) {
      coordinates[index * 2] = previous.coordinates[from * 2];
      coordinates[index * 2 + 1] = previous.coordinates[from * 2 + 1];
    } else {
      if (previous) added.add(index);
      const radius = 16 * Math.sqrt(index + 1);
      coordinates[index * 2] = Math.cos(index * GOLDEN_ANGLE) * radius;
      coordinates[index * 2 + 1] = Math.sin(index * GOLDEN_ANGLE) * radius;
    }
  }
  for (let i = 0; added.size && i < used; i += 2) {
    const a = pairs[i], b = pairs[i + 1];
    const [node, neighbor] = added.has(a) ? [a, b] : [b, a];
    if (!added.has(node) || added.has(neighbor)) continue;
    const angle = node * GOLDEN_ANGLE;
    coordinates[node * 2] = coordinates[neighbor * 2] + 45 * Math.cos(angle);
    coordinates[node * 2 + 1] = coordinates[neighbor * 2 + 1] + 45 * Math.sin(angle);
    added.delete(node);
  }
  return scene;
}

function detectGroups(nodeCount, endpoints, deadline = Infinity) {
  const neighbors = Array.from({ length: nodeCount }, () => []);
  let totalDegree = 0;
  for (let i = 0; i < endpoints.length; i += 2) {
    const a = endpoints[i], b = endpoints[i + 1];
    if (a === b) continue;
    neighbors[a].push(b);
    neighbors[b].push(a);
    totalDegree += 2;
  }

  const membership = Int32Array.from(neighbors, (_, index) => index);
  const groupDegrees = Int32Array.from(neighbors, (links) => links.length);
  // Visit hubs first so their neighbors can join the same group early.
  const order = membership.filter((node) => groupDegrees[node] > 0)
    .sort((a, b) => groupDegrees[b] - groupDegrees[a]);
  const linksByGroup = new Map();
  // Use the local-moving phase of modularity optimization with a fixed sweep limit.
  for (let pass = 0; pass < 12 && performance.now() < deadline; pass++) {
    let moved = false;
    for (let i = 0; i < order.length; i++) {
      if ((i & 63) === 0 && performance.now() >= deadline) break;
      const node = order[i];
      const links = neighbors[node];
      const current = membership[node];
      groupDegrees[current] -= links.length;
      linksByGroup.clear();
      for (const neighbor of links) {
        const group = membership[neighbor];
        linksByGroup.set(group, (linksByGroup.get(group) ?? 0) + 1);
      }

      // Score each group by its observed links to this node minus the expected count.
      const weight = links.length / totalDegree;
      let best = current;
      let bestScore = (linksByGroup.get(current) ?? 0) - weight * groupDegrees[current];
      for (const [group, count] of linksByGroup) {
        const score = count - weight * groupDegrees[group];
        if (score <= bestScore + 1e-10) continue;
        best = group;
        bestScore = score;
      }
      membership[node] = best;
      groupDegrees[best] += links.length;
      moved ||= best !== current;
    }
    if (!moved) break;
  }

  const buckets = new Map();
  return membership.map((group, node) => {
    if (!neighbors[node].length) return 0;
    if (!buckets.has(group)) buckets.set(group, buckets.size + 1);
    return buckets.get(group);
  });
}

function placeInitialNodes(scene, physics, deadline) {
  const { coordinates, degree, endpoints, nodes } = scene;
  const count = nodes.length;
  const parent = Int32Array.from({ length: count }, (_, i) => i);
  const sizes = new Int32Array(count).fill(1);
  function root(node) {
    while (parent[node] !== node) {
      parent[node] = parent[parent[node]];
      node = parent[node];
    }
    return node;
  }
  for (let i = 0; i < endpoints.length; i += 2) {
    let a = root(endpoints[i]), b = root(endpoints[i + 1]);
    if (a === b) continue;
    if (sizes[a] < sizes[b]) [a, b] = [b, a];
    parent[b] = a;
    sizes[a] += sizes[b];
  }

  const groups = scene.groups = detectGroups(count, endpoints, deadline);
  const components = new Map();
  const byGroup = new Map();
  const nodeGroup = new Array(count);
  const spacing = Math.max(26, Math.sqrt(physics.repulsion / Math.max(physics.linkStrength, .01)) * .4);
  for (let i = 0; i < count; i++) {
    const componentId = root(i);
    let component = components.get(componentId);
    if (!component) {
      component = { groups: [], size: sizes[componentId] };
      components.set(componentId, component);
    }
    // Group zero colors all isolates alike, but each has its own bounds.
    const groupId = groups[i] || -1 - i;
    let group = byGroup.get(groupId);
    if (!group) {
      group = { members: [], links: new Map(), x: 0, y: 0 };
      byGroup.set(groupId, group);
      component.groups.push(group);
    }
    group.members.push(i);
    nodeGroup[i] = group;
  }
  for (let i = 0; i < endpoints.length; i += 2) {
    const a = nodeGroup[endpoints[i]], b = nodeGroup[endpoints[i + 1]];
    if (a === b) continue;
    a.links.set(b, (a.links.get(b) ?? 0) + 1);
    b.links.set(a, (b.links.get(a) ?? 0) + 1);
  }

  const ordered = [...components.values()].sort((a, b) => b.size - a.size);
  let area = 0;
  for (const component of ordered) {
    const hasRegions = layoutRegions(component.groups, spacing, degree, deadline);
    if (hasRegions) scene.accelerateLayout = true;
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const group of component.groups) {
      left = Math.min(left, group.x - group.radius);
      top = Math.min(top, group.y - group.radius);
      right = Math.max(right, group.x + group.radius);
      bottom = Math.max(bottom, group.y + group.radius);
    }
    Object.assign(component, { left, top, width: right - left + spacing, height: bottom - top + spacing });
    area += component.width * component.height;
  }

  // Pack whole component bounds into rows so disconnected components start
  // outside one another, even if they contain very different numbers of nodes.
  const rowWidth = Math.max(ordered[0]?.width ?? 0, Math.sqrt(area) * 1.2);
  let x = 0, y = 0, rowHeight = 0, sumX = 0, sumY = 0;
  for (const component of ordered) {
    if (x + component.width > rowWidth) {
      y += rowHeight;
      x = rowHeight = 0;
    }
    for (const group of component.groups) {
      const gx = x - component.left + group.x, gy = y - component.top + group.y;
      group.members.sort((a, b) => degree[b] - degree[a]);
      for (const [rank, index] of group.members.entries()) {
        const radius = spacing * Math.sqrt(rank);
        const angle = rank * GOLDEN_ANGLE;
        coordinates[2 * index] = gx + radius * Math.cos(angle);
        coordinates[2 * index + 1] = gy + radius * Math.sin(angle);
        sumX += coordinates[2 * index];
        sumY += coordinates[2 * index + 1];
      }
    }
    x += component.width;
    rowHeight = Math.max(rowHeight, component.height);
  }
  for (let i = 0; i < count; i++) {
    coordinates[2 * i] -= sumX / count;
    coordinates[2 * i + 1] -= sumY / count;
  }
}

function layoutRegions(groups, spacing, degrees, deadline) {
  if (groups.length < 20 || groups.length > 768 || performance.now() >= deadline) {
    layoutCommunities(groups, spacing, deadline);
    return false;
  }
  // Aggregate the fine coloring communities. Include internal links in
  // each community's degree so a dense core is not merged due to size alone.
  const degreesByGroup = new Map(groups.map(group => [
    group, group.members.reduce((sum, node) => sum + degrees[node], 0),
  ]));
  const totalDegree = [...degreesByGroup.values()].reduce((a, b) => a + b, 0);
  let regions = groups.map(group => ({
    groups: [group], size: group.members.length, degree: degreesByGroup.get(group), links: new Map(),
  }));
  const byGroup = new Map(groups.map((group, i) => [group, regions[i]]));
  for (const [group, region] of byGroup) {
    for (const [neighbor, weight] of group.links) region.links.set(byGroup.get(neighbor), weight);
  }

  while (regions.length > 10 && performance.now() < deadline) {
    let source, target;
    let best = -Infinity;
    for (const region of regions) {
      for (const [neighbor, weight] of region.links) {
        const gain = (weight - region.degree * neighbor.degree / totalDegree)
          / Math.sqrt(region.size * neighbor.size);
        if (gain <= best) continue;
        best = gain;
        source = region;
        target = neighbor;
      }
    }
    if (!source || (regions.length <= 18 && best <= 0)) break;
    target.groups.push(...source.groups);
    target.size += source.size;
    target.degree += source.degree;
    target.links.delete(source);
    for (const [neighbor, weight] of source.links) {
      if (neighbor === target) continue;
      const combined = (target.links.get(neighbor) ?? 0) + weight;
      target.links.set(neighbor, combined);
      neighbor.links.delete(source);
      neighbor.links.set(target, combined);
    }
    regions = regions.filter(region => region !== source);
  }

  if (regions.length > 18) {
    layoutCommunities(groups, spacing, deadline);
    return false;
  }
  for (const region of regions) {
    layoutCommunities(region.groups, spacing, deadline);
    region.radius = Math.max(...region.groups.map(g => Math.hypot(g.x, g.y) + g.radius));
  }
  placeRegionCenters(regions, deadline);
  for (const region of regions) {
    for (const group of region.groups) {
      group.x += region.x;
      group.y += region.y;
    }
  }
  return true;
}

function placeRegionCenters(regions, deadline) {
  // A bounded search over region positions scores the bundle crossings that
  // are most visible in the overview. Shared region endpoints do not cross.
  regions.sort((a, b) => b.size - a.size);
  const position = new Map(regions.map((region, i) => [region, i]));
  const edges = regions.flatMap((region, a) => [...region.links].flatMap(([other, weight]) => {
    const b = position.get(other);
    return b > a ? [{ a, b, weight: Math.sqrt(weight) }] : [];
  }));
  const bundles = edges.length > 64 ? edges.slice().sort((a, b) => b.weight - a.weight).slice(0, 64) : edges;
  const pairs = [];
  for (let i = 0; i < bundles.length; i++) {
    for (let j = i + 1; j < bundles.length; j++) {
      const first = bundles[i], second = bundles[j];
      if (first.a !== second.a && first.a !== second.b && first.b !== second.a && first.b !== second.b) {
        pairs.push([first, second]);
      }
    }
  }
  const slots = regions.map((_, i) => [
    Math.sqrt(i) * Math.cos(i * GOLDEN_ANGLE), Math.sqrt(i) * Math.sin(i * GOLDEN_ANGLE),
  ]);
  const order = regions.map((_, i) => i);
  const side = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
  const score = () => {
    let cost = 0;
    for (const edge of edges) {
      const a = slots[order[edge.a]], b = slots[order[edge.b]];
      cost += .25 * edge.weight * Math.hypot(a[0] - b[0], a[1] - b[1]);
    }
    for (const [first, second] of pairs) {
      const a = slots[order[first.a]], b = slots[order[first.b]];
      const c = slots[order[second.a]], d = slots[order[second.b]];
      if (side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0) {
        cost += first.weight * second.weight;
      }
    }
    return cost;
  };
  let best = score();
  for (let pass = 0; pass < 3 && performance.now() < deadline; pass++) {
    let improved = false;
    for (let i = 0; i < regions.length && performance.now() < deadline; i++) {
      for (let j = i + 1; j < regions.length; j++) {
        [order[i], order[j]] = [order[j], order[i]];
        const cost = score();
        if (cost < best) {
          best = cost;
          improved = true;
        } else {
          [order[i], order[j]] = [order[j], order[i]];
        }
      }
    }
    if (!improved) break;
  }
  let scale = 0;
  for (let i = 0; i < regions.length; i++) {
    const a = slots[order[i]];
    for (let j = i + 1; j < regions.length; j++) {
      const b = slots[order[j]];
      const distance = Math.hypot(a[0] - b[0], a[1] - b[1]);
      scale = Math.max(scale, (regions[i].radius + regions[j].radius) / distance);
    }
  }
  for (let i = 0; i < regions.length; i++) {
    const [x, y] = slots[order[i]];
    regions[i].x = x * scale;
    regions[i].y = y * scale;
  }
}

function layoutCommunities(groups, spacing, deadline) {
  groups.sort((a, b) => b.members.length - a.members.length);
  let occupied = 0;
  for (const [index, group] of groups.entries()) {
    group.radius = spacing * Math.sqrt(group.members.length);
    const distance = 1.25 * spacing * Math.sqrt(occupied);
    group.x = distance * Math.cos(index * GOLDEN_ANGLE);
    group.y = distance * Math.sin(index * GOLDEN_ANGLE);
    occupied += group.members.length;
  }
  if (groups.length < 2 || performance.now() >= deadline) return;
  const sweep = groups.slice();
  const inRegion = new Set(groups);
  // Attract along the sparse community graph, then separate overlapping
  // groups in horizontal order. Limit work for unusually fragmented graphs.
  const iterations = Math.min(24, Math.floor(8_000 / groups.length));
  for (let pass = 0; pass < iterations && performance.now() < deadline; pass++) {
    for (const a of groups) {
      for (const [b, weight] of a.links) {
        if (!inRegion.has(b)) continue;
        const dx = b.x - a.x, dy = b.y - a.y;
        const distance = Math.sqrt(dx * dx + dy * dy);
        const gap = distance - a.radius - b.radius;
        if (gap <= 0) continue;
        const step = Math.min(.09, weight * .008) * gap / distance;
        a.x += dx * step;
        a.y += dy * step;
      }
    }
    for (const group of groups) {
      group.left = group.x - group.radius;
      group.dx = group.dy = 0;
    }
    sweep.sort((a, b) => a.left - b.left);
    for (let i = 0; i < sweep.length; i++) {
      const a = sweep[i];
      const right = a.x + a.radius;
      for (let j = i + 1; j < sweep.length && sweep[j].left < right; j++) {
        const b = sweep[j];
        const dx = b.x - a.x, dy = b.y - a.y;
        const separation = a.radius + b.radius;
        const squared = dx * dx + dy * dy;
        if (squared >= separation * separation || squared === 0) continue;
        const step = .35 * (separation / Math.sqrt(squared) - 1);
        const share = b.members.length / (a.members.length + b.members.length);
        a.dx -= dx * step * share;
        a.dy -= dy * step * share;
        b.dx += dx * step * (1 - share);
        b.dy += dy * step * (1 - share);
      }
    }
    for (const group of groups) {
      group.x += group.dx;
      group.y += group.dy;
    }
  }
}

function groupColor(group, dark) {
  if (group === 0) return (dark ? DARK_DEGREES : LIGHT_DEGREES)[1];
  const hue = (25 + (group - 1) * 137.508) % 360;
  return `hsl(${hue} 56% ${dark ? 65 : 40}%)`;
}

export async function mountGraph(root) {
  const canvas = root.querySelector("canvas");
  const ctx = canvas.getContext("2d");
  const back = root.querySelector("[data-graph-back]");
  const modeButton = root.querySelector("[data-graph-mode]");
  const panel = root.querySelector(".graph-settings");
  const source = panel.querySelector("#graph-source");
  const error = root.querySelector("[data-graph-error]");
  const announcement = root.querySelector("[data-graph-selection]");
  const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
  const { preferences, shared } = await graphSettings();
  let savedPreferences = structuredClone(preferences);
  let savingPreferences = Promise.resolve();
  const sliders = new Map(Array.from(panel.querySelectorAll('.graph-slider input[type="range"]'),
    (input) => [input, input.closest("fieldset").dataset.settingsGroup]));
  const notesOnly = panel.querySelector('[value="notes"]');
  const dailies = panel.querySelector('[name="graph-dailies"]');
  const bibliography = panel.querySelector('[name="graph-bibliography"]');
  const indexLinks = panel.querySelector('[name="graph-index"]');
  const arrows = panel.querySelector('[name="graph-arrows"]');
  const swatches = Array.from(panel.querySelectorAll("[data-link-color]"));
  const colorDialog = panel.querySelector(".graph-color-dialog");
  const colorPicker = colorDialog.querySelector("#graph-color-picker");
  const colorCode = colorDialog.querySelector("#graph-color-code");
  let editedKind, draftDefault;
  const groupColoring = panel.querySelector('[name="graph-coloring"][value="groups"]');
  const physics = {};
  const labelSettings = {};
  const viewSettings = {};
  const sliderSettings = { physics, labels: labelSettings, view: viewSettings };
  let physicsFrame = 0;
  for (const [input, group] of sliders) {
    const saved = preferences[group]?.[input.name];
    if (Number.isFinite(saved)) input.value = saved;
    readSlider(input);
  }
  const camera = { x: 0, y: 0, k: 1 };
  let data, scene, request, worker, poll, cameraMotion, painter;
  let visible = false, neighborMode = false, layoutHeat = "initial", autoFit = true;
  let frame = 0, width = 0, height = 0, ratio = 1, highlightId = null, lastSelection = null, neighborhood = null;
  let requestedFocus = null, press = null, clickTimer = 0, hoverPoint = null, lastClick = null;
  let layoutRevision = 0;

  const sizeObserver = new ResizeObserver(resize);
  const themeObserver = new MutationObserver(() => {
    updateLinkControls();
    schedule();
  });
  themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  panel.querySelector('[value="all"]').checked = !preferences.notesOnly;
  notesOnly.checked = Boolean(preferences.notesOnly);
  dailies.checked = Boolean(preferences.dailies);
  // Start each workspace with the citation layer focused on direct links.
  preferences.bibliography = false;
  preferences.indexLinks ??= indexLinks.defaultChecked;
  preferences.arrows ??= arrows.defaultChecked;
  preferences.coloring ??= groupColoring.defaultChecked ? "groups" : "degree";
  indexLinks.checked = preferences.indexLinks;
  arrows.checked = preferences.arrows;
  preferences.bibliographyColor ??= LEGACY_LINK_COLORS.has(preferences.indexColor) ? preferences.indexColor : "auto";
  updateLinkControls();
  for (const swatch of swatches) {
    swatch.addEventListener("click", () => {
      editedKind = swatch.dataset.linkColor;
      colorDialog.querySelector("h2").textContent = swatch.getAttribute("aria-label");
      setColorDraft(linkColor(editedKind, darkTheme()), !customLinkColor(editedKind, darkTheme()));
      colorDialog.showModal();
      colorCode.select();
    });
  }
  colorPicker.addEventListener("input", () => setColorDraft(colorPicker.value, false));
  colorCode.addEventListener("input", () => {
    draftDefault = false;
    const color = parseRgb(colorCode.value);
    colorCode.setCustomValidity(color ? "" : "Enter #RRGGBB or three RGB values from 0 to 255.");
    if (color) colorPicker.value = color;
  });
  colorDialog.querySelector("[data-color-default]").addEventListener("click", () => {
    setColorDraft(LINK_DEFAULTS[editedKind][Number(darkTheme())], true);
  });
  colorDialog.querySelector("[data-color-cancel]").addEventListener("click", () => colorDialog.close());
  colorDialog.querySelector("form").addEventListener("submit", (event) => {
    event.preventDefault();
    preferences[LINK_COLOR_KEYS[editedKind]] = draftDefault ? "auto" : colorPicker.value;
    savePreferences();
    updateLinkControls();
    schedule();
    colorDialog.close();
  });
  panel.querySelector('[name="graph-coloring"][value="degree"]').checked = preferences.coloring !== "groups";
  groupColoring.checked = preferences.coloring === "groups";
  panel.addEventListener("input", ({ target }) => {
    const group = sliders.get(target);
    if (!group) return;
    readSlider(target);
    if (group === "physics") queuePhysics();
    if (group === "labels") schedule();
  });
  panel.addEventListener("change", ({ target }) => {
    if (target === source) {
      autoFit = true;
      if (data) rebuild();
      return;
    }
    if (sliders.has(target)) {
      savePreferences();
      return;
    }
    if (target.name === "graph-coloring") {
      preferences.coloring = groupColoring.checked ? "groups" : "degree";
      savePreferences();
      schedule();
      return;
    }
    if (target === arrows) {
      preferences.arrows = arrows.checked;
      savePreferences();
      schedule();
      return;
    }
    if (![notesOnly, dailies, bibliography, indexLinks].includes(target) && target.name !== "graph-nodes") return;
    preferences.notesOnly = notesOnly.checked;
    preferences.dailies = dailies.checked;
    preferences.bibliography = bibliography.checked;
    preferences.indexLinks = indexLinks.checked;
    updateLinkControls();
    savePreferences();
    if (data) rebuild();
  });
  panel.querySelector("[data-reset-physics]").addEventListener("click", () => {
    for (const [input, group] of sliders) {
      if (group !== "physics") continue;
      input.value = input.defaultValue;
      readSlider(input);
    }
    queuePhysics();
    savePreferences();
  });
  modeButton.addEventListener("click", () => {
    if (!scene) return;
    neighborMode = !neighborMode;
    const focus = highlightId || lastSelection || visibleId(requestedFocus) || scene.nodes[0]?.id;
    select(neighborMode ? focus : null, true, true);
  });
  updateMode();

  function darkTheme() {
    return document.documentElement.dataset.theme === "dark";
  }

  function customLinkColor(kind, dark) {
    const value = preferences[LINK_COLOR_KEYS[kind]];
    return LEGACY_LINK_COLORS.get(value)?.[Number(dark)] ?? (typeof value === "string" && parseRgb(value));
  }

  function linkColor(kind, dark) {
    return customLinkColor(kind, dark) || LINK_DEFAULTS[kind][Number(dark)];
  }

  function setColorDraft(color, useDefault) {
    draftDefault = useDefault;
    colorCode.value = colorPicker.value = color;
    colorCode.setCustomValidity("");
  }

  function updateLinkControls() {
    bibliography.disabled = !indexLinks.checked;
    const dark = darkTheme();
    for (const swatch of swatches) {
      swatch.style.backgroundColor = linkColor(swatch.dataset.linkColor, dark);
    }
  }

  function readSlider(input) {
    const group = sliders.get(input);
    const value = input.valueAsNumber;
    sliderSettings[group][input.name] = value;
    const number = value.toFixed(input.step.split(".")[1]?.length ?? 0);
    let text = number;
    if (input.name === "zoom") text = value === 0 ? "Always" : number + "×";
    if (input.name === "scrollSensitivity") text = number + "%";
    panel.querySelector(`output[for="${input.id}"]`).value = text;
    if (text !== number) input.setAttribute("aria-valuetext", text);
  }

  function savePreferences() {
    preferences.physics = { ...physics };
    preferences.labels = { ...labelSettings };
    preferences.view = { ...viewSettings };
    if (!shared) {
      try { localStorage.setItem(SETTINGS_KEY, JSON.stringify(preferences)); } catch { /* Keep tab settings. */ }
      return;
    }
    const next = structuredClone(preferences);
    savingPreferences = savingPreferences.then(async () => {
      const changed = changedSettings(savedPreferences, next);
      if (Object.keys(changed).length) await updateSharedSettings(changed);
      savedPreferences = next;
    }).catch(error => console.warn("Could not save PKMS graph settings", error));
  }

  function queuePhysics() {
    if (physicsFrame) return;
    physicsFrame = requestAnimationFrame(() => {
      physicsFrame = 0;
      if (!scene?.nodes.length) return;
      stopCamera();
      if (worker) {
        worker.postMessage({ type: "physics", revision: ++layoutRevision, physics });
      } else {
        layoutHeat = "settings";
        startLayout();
      }
    });
  }

  function updateMode() {
    const label = neighborMode ? "Full graph" : "Neighbors";
    modeButton.setAttribute("aria-label", label);
    modeButton.dataset.tooltip = label;
    const icon = root.querySelector(neighborMode ? "[data-graph-full-icon]" : "[data-graph-neighbor-icon]");
    modeButton.replaceChildren(icon.content.cloneNode(true));
  }

  function visibleId(id) {
    if (scene?.byId.has(id)) return id;
    const parent = data?.nodes.find((node) => node.id === id)?.parent;
    return scene?.byId.has(parent) ? parent : null;
  }

  function select(id, fitSelection = false, animateFit = false) {
    if (scene) scene.largeView = null;
    highlightId = visibleId(id);
    neighborhood = null;
    if (highlightId) {
      lastSelection = highlightId;
      const index = scene.byId.get(highlightId);
      neighborhood = new Set([index]);
      const { endpoints } = scene;
      for (let i = 0; i < endpoints.length; i += 2) {
        if (endpoints[i] === index) neighborhood.add(endpoints[i + 1]);
        if (endpoints[i + 1] === index) neighborhood.add(endpoints[i]);
      }
      const { title, source: owner } = scene.nodes[index];
      announcement.textContent = owner ? title + " · " + owner : title;
    } else {
      announcement.textContent = "";
      neighborMode = false;
    }
    if (fitSelection) {
      autoFit = true;
      fit(animateFit);
    }
    updateMode();
    schedule();
  }

  function stopCamera() {
    cameraMotion = undefined;
    autoFit = false;
  }

  function rebuild(liveUpdate = false) {
    stopLayout();
    const firstScene = !scene;
    scene = project(data, preferences, scene, source.value, physics);
    layoutHeat = firstScene ? "initial" : "change";
    const focus = visibleId(highlightId) || (firstScene ? visibleId(requestedFocus) : null);
    if (liveUpdate && !firstScene) autoFit = Boolean(cameraMotion);
    select(focus, autoFit);
    startLayout();
    if (press?.moved && press.node) pin(press);
  }

  async function watch() {
    if (!visible || document.hidden || request) return;
    const controller = new AbortController();
    request = controller;
    const signal = controller.signal;
    try {
      if (data) {
        const response = await fetch("/workspace/generation", { signal });
        if (!response.ok) throw new Error("Graph unavailable");
        if (await response.json() === data.generation) {
          error.hidden = true;
          return;
        }
      }
      const response = await fetch("/workspace/graph-data", { signal });
      if (!response.ok) throw new Error("Graph unavailable");
      const next = await response.json();
      if (signal.aborted) return;
      data = next;
      const names = [...new Set(data.nodes.map((node) => node.source).filter(Boolean))].sort();
      const selectedSource = source.value;
      source.replaceChildren(new Option("All sources", ""),
        ...names.map((name) => new Option(name, name)));
      if (names.includes(selectedSource)) source.value = selectedSource;
      source.closest("label").hidden = !names.length;
      const biblioRow = bibliography.closest(".graph-link-row");
      biblioRow.hidden = !data.nodes.some((node) => node.bibliography_only)
        && !data.edges.some((edge) => edge.kind === "bibliography");
      const hasIndex = !biblioRow.hidden
        || data.nodes.some((node) => node.index_only || node.unindexed_title !== undefined)
        || data.edges.some((edge) => edge.kind === "citation");
      indexLinks.closest(".graph-link-row").hidden = !hasIndex;
      error.hidden = true;
      rebuild(true);
    } catch (failure) {
      if (!signal.aborted) {
        error.textContent = failure.message;
        error.hidden = false;
      }
    } finally {
      if (request === controller) request = undefined;
    }
  }

  function show(focus, reader, fromHistory) {
    visible = true;
    requestedFocus = (fromHistory && lastSelection) || focus;
    back.href = reader;
    neighborMode = false;
    if (focus && source.value && data?.nodes.some((node) => node.id === focus && node.source !== source.value)) {
      source.value = "";
      rebuild();
    }
    select(requestedFocus, true);
    sizeObserver.observe(canvas);
    resize();
    watch();
    clearInterval(poll);
    poll = setInterval(watch, 1000);
    startLayout();
  }

  function hide() {
    visible = false;
    if (colorDialog.open) colorDialog.close();
    panel.hidePopover();
    hoverPoint = null;
    clearInterval(poll);
    clearTimeout(clickTimer);
    clickTimer = 0;
    lastClick = null;
    press = null;
    cameraMotion = undefined;
    request?.abort();
    request = undefined;
    sizeObserver.disconnect();
    stopLayout();
    cancelAnimationFrame(frame);
    cancelAnimationFrame(physicsFrame);
    frame = physicsFrame = 0;
    releasePainter();
    if (scene) {
      scene.largeView = null;
      releaseLargeGraphResources(scene.links);
    }
    canvas.width = canvas.height = 0;
  }

  function startLayout() {
    if (!visible || document.hidden || !layoutHeat || worker || !ctx || !scene?.nodes.length) return;
    const current = scene;
    const run = new Worker("/workspace/graph-worker.js");
    worker = run;
    run.onmessage = ({ data: snapshot }) => {
      if (run !== worker || current !== scene) return;
      scene.coordinates = snapshot.coordinates;
      scene.largeView = null;
      if (press?.moved && press.node) copyPinPosition(press);
      else if (snapshot.done && snapshot.revision === layoutRevision) {
        layoutHeat = null;
        stopLayout();
      }
      if (autoFit) fit();
      schedule();
    };
    run.onerror = () => {
      if (run !== worker) return;
      layoutHeat = null;
      stopLayout();
      schedule();
    };
    run.postMessage({
      type: "layout",
      revision: layoutRevision,
      coordinates: scene.coordinates,
      endpoints: scene.endpoints,
      motion: !reducedMotion.matches,
      accelerate: Boolean(scene.accelerateLayout),
      heat: layoutHeat,
      physics,
    });
  }

  function stopLayout() {
    worker?.terminate();
    worker = undefined;
  }

  document.addEventListener("visibilitychange", () => {
    if (!visible) return;
    if (document.hidden) {
      stopLayout();
    } else {
      watch();
      startLayout();
      if (press?.moved && press.node) pin(press);
    }
  });

  function resize() {
    if (!visible || !ctx) return;
    width = canvas.clientWidth;
    height = canvas.clientHeight;
    ratio = Math.min(devicePixelRatio, 2);
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    if (autoFit) fit();
    schedule();
  }

  function fit(animate = false) {
    if (!scene?.nodes.length || !width || !height) return;
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    const points = neighborhood ?? scene.nodes.keys();
    for (const at of points) {
      const x = scene.coordinates[at * 2], y = scene.coordinates[at * 2 + 1];
      minX = Math.min(minX, x);
      minY = Math.min(minY, y);
      maxX = Math.max(maxX, x);
      maxY = Math.max(maxY, y);
    }
    const padding = Math.min(90, Math.min(width, height) * .14);
    const target = {
      x: (minX + maxX) / 2,
      y: (minY + maxY) / 2,
      k: Math.min(2, (width - padding * 2) / Math.max(maxX - minX, 35),
        (height - padding * 2) / Math.max(maxY - minY, 35)),
    };
    moveCamera(target, animate);
  }

  function moveCamera(target, animate) {
    if (animate && !reducedMotion.matches) {
      cameraMotion = { from: { ...camera }, to: target, started: performance.now() };
    } else if (cameraMotion) {
      cameraMotion.to = target;
    } else {
      Object.assign(camera, target);
    }
  }

  function screenX(at) { return width / 2 + (scene.coordinates[at * 2] - camera.x) * camera.k; }
  function screenY(at) { return height / 2 + (scene.coordinates[at * 2 + 1] - camera.y) * camera.k; }
  function radius(at) {
    return Math.max(1, Math.min(23, 3 * Math.sqrt(3 + scene.degree[at] * .5) * camera.k ** .4));
  }

  function indexLargeScene() {
    return scene.largeView ??= createLargeGraphView(scene.coordinates, scene.links, neighborhood);
  }

  function clusterRadius(cluster) {
    return Math.min(20, 6 + 2.5 * Math.log2(cluster.count));
  }

  function pointRadius(point) {
    return typeof point === "number" ? radius(point) : clusterRadius(point);
  }

  function releasePainter() {
    painter?.destroy();
    painter = undefined;
    delete canvas.dataset.renderedNodes;
    delete canvas.dataset.renderedLinks;
    delete canvas.dataset.renderedClusters;
    delete canvas.dataset.renderer;
  }

  function schedule() {
    if (visible && ctx && !frame) frame = requestAnimationFrame(draw);
  }

  function draw(now) {
    frame = 0;
    if (cameraMotion) {
      const { from, to, started } = cameraMotion;
      const progress = Math.min(1, (now - started) / 450);
      const eased = 1 - (1 - progress) ** 3;
      camera.k = from.k * (to.k / from.k) ** eased;
      // Keep the approaching neighborhood in view while magnification rises.
      const distance = (1 - eased) * Math.min(1, from.k / camera.k);
      camera.x = to.x + (from.x - to.x) * distance;
      camera.y = to.y + (from.y - to.y) * distance;
      if (progress < 1) schedule();
      else cameraMotion = undefined;
    }
    ctx.clearRect(0, 0, width, height);
    if (!scene) return;
    if (scene.nodes.length >= LARGE_GRAPH_SIZE) {
      if (width && height) drawLarge();
      return;
    }
    if (painter) releasePainter();
    const dark = document.documentElement.dataset.theme === "dark";
    const colors = dark ? DARK_DEGREES : LIGHT_DEGREES;
    const highlight = dark ? "#b48ead" : "#7e5489";
    const { endpoints, nodes, degree } = scene;
    const grouped = preferences.coloring === "groups";
    if (grouped) scene.groups ??= detectGroups(nodes.length, endpoints);
    const hoverIndex = hoverPoint ? hit(hoverPoint.x, hoverPoint.y) : -1;

    function drawLinks(pairs, emphasized, directed) {
      ctx.beginPath();
      for (let i = 0; i < pairs.length; i += 2) {
        const a = pairs[i], b = pairs[i + 1];
        const local = Boolean(neighborhood?.has(a) && neighborhood.has(b));
        if (emphasized !== local) continue;
        const x = screenX(a), y = screenY(a), u = screenX(b), v = screenY(b);
        if ((x < 0 && u < 0) || (x > width && u > width) || (y < 0 && v < 0) || (y > height && v > height)) continue;
        ctx.moveTo(x, y);
        ctx.lineTo(u, v);
        if (directed) {
          const distance = Math.hypot(u - x, v - y);
          const tipGap = radius(b) + 2;
          if (distance <= tipGap + radius(a) + 8) continue;
          const dx = (u - x) / distance, dy = (v - y) / distance;
          const tipX = u - tipGap * dx, tipY = v - tipGap * dy;
          const baseX = tipX - 7 * dx, baseY = tipY - 7 * dy;
          ctx.moveTo(baseX + 4 * dy, baseY - 4 * dx);
          ctx.lineTo(tipX, tipY);
          ctx.lineTo(baseX - 4 * dy, baseY + 4 * dx);
        }
      }
      ctx.stroke();
    }
    ctx.lineWidth = 1;
    for (const [kind, pairs] of Object.entries(scene.links)) {
      if (!pairs.length) continue;
      const ordinary = kind === "ordinary" || kind === "containment";
      const directed = arrows.checked && kind !== "containment";
      ctx.strokeStyle = linkColor(ordinary ? "ordinary" : kind, dark);
      ctx.globalAlpha = neighborhood ? .24 : .75;
      ctx.setLineDash(kind === "bibliography" ? [5, 3] : []);
      drawLinks(pairs, false, directed);
      if (neighborhood) {
        ctx.globalAlpha = .9;
        if (ordinary && !customLinkColor("ordinary", dark)) ctx.strokeStyle = highlight;
        drawLinks(pairs, true, directed);
      }
    }
    ctx.setLineDash([]);

    const batches = [];
    const localBatches = [];
    const labels = [];
    for (let i = 0; i < nodes.length; i++) {
      const local = Boolean(neighborhood?.has(i));
      const x = screenX(i), y = screenY(i), r = radius(i);
      if (x + r < 0 || x - r > width || y + r < 0 || y - r > height) continue;
      const bucket = grouped ? scene.groups[i] : Math.min(degree[i], colors.length - 1);
      const target = local ? localBatches : batches;
      (target[local && !grouped ? 0 : bucket] ??= []).push(i);
      if (i === hoverIndex || camera.k >= labelSettings.zoom) labels.push(i);
    }
    function drawNodes(indices, color) {
      ctx.beginPath();
      for (const i of indices) {
        const x = screenX(i), y = screenY(i), r = radius(i);
        ctx.moveTo(x + r, y);
        ctx.arc(x, y, r, 0, Math.PI * 2);
      }
      ctx.fillStyle = color;
      ctx.fill();
    }
    ctx.globalAlpha = neighborhood ? .32 : 1;
    batches.forEach((indices, i) => drawNodes(indices, grouped ? groupColor(i, dark) : colors[i]));
    ctx.globalAlpha = 1;
    localBatches.forEach((indices, i) => drawNodes(indices, grouped ? groupColor(i, dark) : highlight));
    const selected = scene.byId.get(highlightId);
    if (selected !== undefined) {
      const selectionColor = dark ? "#dfdfdf" : "#323444";
      if (grouped) {
        const r = radius(selected) + 1;
        ctx.beginPath();
        ctx.ellipse(screenX(selected), screenY(selected), r, r, 0, 0, Math.PI * 2);
        ctx.lineWidth = 2;
        ctx.strokeStyle = selectionColor;
        ctx.stroke();
      } else {
        drawNodes([selected], selectionColor);
      }
    }
    if (hoverIndex >= 0) {
      const r = radius(hoverIndex) + 3;
      ctx.beginPath();
      ctx.ellipse(screenX(hoverIndex), screenY(hoverIndex), r, r, 0, 0, Math.PI * 2);
      ctx.lineWidth = 2;
      ctx.strokeStyle = highlight;
      ctx.stroke();
    }

    drawLabels(labels, hoverIndex, selected, dark, highlight);
  }

  function drawLarge() {
    painter ??= createGraphPainter(canvas, ctx, schedule);
    const index = indexLargeScene();
    const { points, links } = index.view(camera, width, height);
    const hovered = hoverPoint ? index.hit(camera, width, height, hoverPoint.x, hoverPoint.y, pointRadius) : -1;
    const hoverIndex = typeof hovered === "number" ? hovered : -1;
    const selected = scene.byId.get(highlightId);
    const dark = darkTheme();
    const colors = dark ? DARK_DEGREES : LIGHT_DEGREES;
    const highlight = dark ? "#b48ead" : "#7e5489";
    const grouped = preferences.coloring === "groups";
    if (grouped) scene.groups ??= detectGroups(scene.nodes.length, scene.endpoints);
    const pointX = (point) => typeof point === "number" ? screenX(point) : width / 2 + (point.x - camera.x) * camera.k;
    const pointY = (point) => typeof point === "number" ? screenY(point) : height / 2 + (point.y - camera.y) * camera.k;

    painter.begin(width, height, ratio);
    let renderedLinks = 0;
    for (const [kind, pairs] of Object.entries(links)) {
      const ordinary = kind === "ordinary" || kind === "containment";
      const color = linkColor(ordinary ? "ordinary" : kind, dark);
      const emphasized = ordinary && !customLinkColor("ordinary", dark) ? highlight : color;
      const dashed = kind === "bibliography";
      const directed = arrows.checked && kind !== "containment";
      for (let i = 0; i < pairs.length; i += 2) {
        const a = pairs[i], b = pairs[i + 1];
        const x = pointX(a), y = pointY(a), u = pointX(b), v = pointY(b);
        const detail = typeof a === "number" && typeof b === "number";
        const local = detail && neighborhood?.has(a) && neighborhood.has(b);
        const stroke = local ? emphasized : color;
        const alpha = local ? .9 : neighborhood ? .24 : detail ? .75 : .4;
        painter.line(x, y, u, v, stroke, alpha, dashed);
        renderedLinks++;
        if (!directed || !detail) continue;
        const distance = Math.hypot(u - x, v - y);
        const gap = radius(b) + 2;
        if (distance <= gap + radius(a) + 8) continue;
        const dx = (u - x) / distance, dy = (v - y) / distance;
        const tipX = u - gap * dx, tipY = v - gap * dy;
        const baseX = tipX - 7 * dx, baseY = tipY - 7 * dy;
        painter.line(baseX + 4 * dy, baseY - 4 * dx, tipX, tipY, stroke, alpha, dashed);
        painter.line(tipX, tipY, baseX - 4 * dy, baseY + 4 * dx, stroke, alpha, dashed);
      }
    }

    const labels = [];
    let renderedNodes = 0, renderedClusters = 0;
    for (const point of points) {
      const detail = typeof point === "number";
      const representative = detail ? point : point.representative;
      const r = pointRadius(point);
      const x = pointX(point), y = pointY(point);
      if (x + r < 0 || y + r < 0 || x - r > width || y - r > height) continue;
      const local = detail && neighborhood?.has(point);
      const color = grouped ? groupColor(scene.groups[representative], dark)
        : local ? highlight : colors[Math.min(scene.degree[representative], colors.length - 1)];
      const alpha = neighborhood && !local ? .32 : 1;
      if (detail) {
        renderedNodes++;
        if (point === hoverIndex || camera.k >= labelSettings.zoom) labels.push(point);
      } else {
        renderedClusters++;
      }
      painter.circle(x, y, r, color, alpha, !detail);
    }
    painter.flush();
    canvas.dataset.renderer = painter.backend;
    canvas.dataset.renderedNodes = renderedNodes;
    canvas.dataset.renderedClusters = renderedClusters;
    canvas.dataset.renderedLinks = renderedLinks;

    function ring(point, extra, color) {
      ctx.beginPath();
      ctx.arc(pointX(point), pointY(point), pointRadius(point) + extra, 0, Math.PI * 2);
      ctx.lineWidth = 2;
      ctx.strokeStyle = color;
      ctx.stroke();
    }
    if (selected !== undefined) {
      const selectionColor = dark ? "#dfdfdf" : "#323444";
      if (grouped) ring(selected, 1, selectionColor);
      else {
        ctx.beginPath();
        ctx.arc(screenX(selected), screenY(selected), radius(selected), 0, Math.PI * 2);
        ctx.fillStyle = selectionColor;
        ctx.fill();
      }
    }
    if (hovered !== -1) ring(hovered, 3, highlight);
    drawLabels(labels, hoverIndex, selected, dark, highlight);
    if (typeof hovered !== "number") {
      ctx.font = "bold 12px sans-serif";
      ctx.fillStyle = highlight;
      const label = hovered.count.toLocaleString() + " nodes";
      const inset = Math.min(width / 2, ctx.measureText(label).width / 2 + 3);
      const x = Math.max(inset, Math.min(width - inset, pointX(hovered)));
      const y = pointY(hovered) - pointRadius(hovered) - 18;
      ctx.fillText(label, x, y >= 4 ? y : pointY(hovered) + pointRadius(hovered) + 6);
    }
  }

  function drawLabels(labels, hoverIndex, selected, dark, highlight) {
    const { nodes, degree } = scene;
    const labelColor = dark ? "#c0c5ce" : "#323444";
    ctx.textBaseline = "top";
    ctx.textAlign = "center";
    const occupied = [];
    labels.sort((a, b) => Number(b === hoverIndex) - Number(a === hoverIndex)
      || Number(b === selected) - Number(a === selected) || degree[b] - degree[a]);
    for (const i of labels.slice(0, 100)) {
      const hovered = i === hoverIndex;
      ctx.font = hovered ? "bold 12px sans-serif" : "12px sans-serif";
      ctx.fillStyle = hovered ? highlight : labelColor;
      const title = nodes[i].title;
      const text = truncateLabel(title, labelSettings.length);
      const metrics = ctx.measureText(text);
      const half = metrics.width / 2 + 3;
      const nodeY = screenY(i), r = radius(i);
      let x = screenX(i), y = nodeY + r + 3;
      if (hovered) {
        const inset = Math.min(half, width / 2);
        x = Math.max(inset, Math.min(width - inset, x));
        // Leave room for the grab cursor even at the edge of the node's hit area.
        const above = Math.min(nodeY - r - 6, hoverPoint.y - 24) - metrics.actualBoundingBoxDescent;
        y = above - metrics.actualBoundingBoxAscent >= 4
          ? above
          : Math.max(nodeY + r + 6, hoverPoint.y + 32) + metrics.actualBoundingBoxAscent;
      }
      if (occupied.some(([a, b, c]) => Math.abs(y - b) < 15 && Math.abs(x - a) < half + c)) continue;
      occupied.push([x, y, half]);
      ctx.fillText(text, x, y);
    }
  }

  function hit(x, y) {
    if (scene?.nodes.length >= LARGE_GRAPH_SIZE) {
      return indexLargeScene().hit(camera, width, height, x, y, pointRadius);
    }
    let closest = -1, distance = Infinity;
    for (let i = 0; i < (scene?.nodes.length || 0); i++) {
      const delta = Math.hypot(x - screenX(i), y - screenY(i));
      if (delta < distance && delta <= radius(i) + 5) {
        closest = i;
        distance = delta;
      }
    }
    return closest;
  }

  function copyPinPosition(point) {
    const index = scene?.byId.get(point.node.id);
    if (index !== undefined) {
      scene.coordinates[index * 2] = point.worldX;
      scene.coordinates[index * 2 + 1] = point.worldY;
      scene.largeView = null;
    }
    return index;
  }

  function pin(point) {
    const index = copyPinPosition(point);
    if (index === undefined) return;
    layoutHeat ||= "drag";
    startLayout();
    worker?.postMessage({ type: "pin", revision: ++layoutRevision, index, x: point.worldX, y: point.worldY });
  }

  canvas.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || press) return;
    canvas.setPointerCapture(event.pointerId);
    stopCamera();
    const point = hit(event.offsetX, event.offsetY);
    const index = typeof point === "number" ? point : -1;
    press = {
      pointer: event.pointerId, x: event.offsetX, y: event.offsetY, moved: false, node: scene?.nodes[index],
      cluster: typeof point === "number" ? null : point,
      worldX: scene?.coordinates[index * 2], worldY: scene?.coordinates[index * 2 + 1],
    };
  });
  function updateHover(event) {
    hoverPoint = event.pointerType === "touch" ? null : { x: event.offsetX, y: event.offsetY };
  }

  canvas.addEventListener("pointerenter", (event) => {
    updateHover(event);
    schedule();
  });
  canvas.addEventListener("pointermove", (event) => {
    updateHover(event);
    if (!press) {
      schedule();
      return;
    }
    if (press.pointer !== event.pointerId) return;
    const dx = event.offsetX - press.x, dy = event.offsetY - press.y;
    if (!press.moved && Math.hypot(dx, dy) < 4) return;
    press.moved = true;
    press.x = event.offsetX;
    press.y = event.offsetY;
    clearTimeout(clickTimer);
    lastClick = null;
    if (press.node) {
      press.worldX += dx / camera.k;
      press.worldY += dy / camera.k;
      pin(press);
    } else {
      camera.x -= dx / camera.k;
      camera.y -= dy / camera.k;
    }
    schedule();
  });

  function releasePointer(event) {
    if (press?.pointer !== event.pointerId) return;
    if (press.moved && press.node) worker?.postMessage({ type: "release", revision: ++layoutRevision });
    press = null;
  }

  canvas.addEventListener("pointerup", (event) => {
    if (press?.pointer === event.pointerId && !press.moved) {
      const point = press;
      const node = point.node;
      clearTimeout(clickTimer);
      if (point.cluster) {
        lastClick = null;
        const { x, y, size } = point.cluster;
        moveCamera({ x, y, k: Math.min(12, Math.max(camera.k * 2, Math.min(width, height) * .55 / size)) }, true);
        schedule();
      } else if (node && lastClick?.node?.id === node.id && performance.now() - lastClick.at < 450
          && Math.hypot(point.x - lastClick.x, point.y - lastClick.y) < 8) {
        lastClick = null;
        lastSelection = node.id;
        window.pkmsNavigate(node.href);
      } else {
        lastClick = { ...point, at: performance.now() };
        clickTimer = setTimeout(() => select(node?.id, Boolean(node), true), node ? 260 : 0);
      }
    }
    releasePointer(event);
  });
  canvas.addEventListener("pointercancel", releasePointer);
  canvas.addEventListener("pointerleave", () => { hoverPoint = null; schedule(); });
  canvas.addEventListener("wheel", (event) => {
    event.preventDefault();
    clearTimeout(clickTimer);
    stopCamera();
    const mode = event.deltaMode;
    const unit = mode === WheelEvent.DOM_DELTA_LINE ? 16 : mode === WheelEvent.DOM_DELTA_PAGE ? height : 1;
    const delta = Math.max(-100, Math.min(100, event.deltaY * unit));
    const rate = .006 * viewSettings.scrollSensitivity / 100;
    const next = Math.max(.001, Math.min(12, camera.k * Math.exp(-delta * rate)));
    camera.x += (event.offsetX - width / 2) * (1 / camera.k - 1 / next);
    camera.y += (event.offsetY - height / 2) * (1 / camera.k - 1 / next);
    camera.k = next;
    schedule();
  }, { passive: false });
  canvas.addEventListener("keydown", (event) => {
    if (!scene?.nodes.length) return;
    const selected = scene.byId.get(highlightId);
    if (event.key === "Escape") {
      neighborMode = false;
      select(null, true);
    } else if (event.key === "Enter" && selected !== undefined) {
      window.pkmsNavigate(scene.nodes[selected].href);
    } else if (["ArrowUp", "ArrowLeft", "ArrowDown", "ArrowRight"].includes(event.key)) {
      const delta = ["ArrowUp", "ArrowLeft"].includes(event.key) ? -1 : 1;
      const next = selected === undefined ? 0 : (selected + delta + scene.nodes.length) % scene.nodes.length;
      select(scene.nodes[next].id, true);
    } else {
      return;
    }
    event.preventDefault();
  });

  return { show, hide };
}
