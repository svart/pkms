(() => {
  const palette = document.querySelector(".launcher");
  const input = document.getElementById("launcher-query");
  const list = document.getElementById("launcher-results");
  const status = palette.querySelector(".launcher-status");
  const preview = document.getElementById("launcher-preview");
  const context = document.getElementById("launcher-context");
  const scopes = palette.querySelector(".launcher-scopes");
  const source = document.getElementById("launcher-source");
  const workspaceStatus = document.querySelector("body > .workspace-status");
  const note = () => document.getElementById("workspace-note")?.dataset.note;
  const graphLink = () => document.querySelector("[data-current-graph]");
  const recentKey = "pkms-reader-recent";
  const contextKey = "pkms-launcher-context";
  try { context.checked = localStorage.getItem(contextKey) === "true"; }
  catch { /* The checkbox still works without browser storage. */ }
  let origin, timer, request, selected, results = [];
  let previewRequest;
  const scopeOptions = [
    ["All", "All", "@all"], ["Note", "Notes", "@notes"], ["Heading", "Headings", "@headings"],
    ["Text", "Text", "@text"], ["Tags", "Tags", "@tags"], ["Current", "In this note", "@local"],
  ];
  const scopeTokens = new Map(scopeOptions.map(([value, , token]) => [token, value]));
  const tokens = /(?:\\(?:[\s\S]|$)|"(?:\\[\s\S]|[^"\\])*(?:"|$)|[^\s"\\])+/gu;
  let searchScope = "All";
  let maximum = 30;
  let sourcesLoaded = false;

  const readSession = (key, fallback) => {
    try { return JSON.parse(sessionStorage.getItem(key)) ?? fallback; }
    catch { return fallback; }
  };
  const writeSession = (key, value) => {
    try { sessionStorage.setItem(key, JSON.stringify(value)); }
    catch { /* Reading and searching still work without browser storage. */ }
  };
  const localUrl = (value, path) => {
    if (typeof value !== "string" || !value.startsWith("/")) return null;
    const url = new URL(value, location.href);
    return url.origin === location.origin && url.pathname === path ? url : null;
  };
  const wake = (message) => {
    workspaceStatus.textContent = message;
    workspaceStatus.hidden = false;
  };
  function recentReaders(latest) {
    const saved = readSession(recentKey, []);
    const rows = latest ? [latest, ...saved] : saved;
    const unique = [];
    for (const row of rows) {
      // Older history entries only stored the note title and the visited URL.
      if (!unique.some((other) => row.note && other.note ? row.note === other.note : row.title === other.title)) {
        unique.push(row);
      }
    }
    return unique;
  }

  function recordReader() {
    const current = note();
    if (location.pathname === "/" && current) {
      const href = location.pathname + location.search + location.hash;
      const title = document.querySelector("main h1")?.textContent;
      writeSession(recentKey, recentReaders({ title, href, note: current, kind: "Recent" }).slice(0, 12));
    }
  }

  window.addEventListener("pageshow", (event) => {
    recordReader();
    const info = document.getElementById("workspace-note");
    if (!event.persisted && info?.dataset.stale === "true") {
      history.replaceState(history.state, "", location.pathname + location.search);
      window.scrollTo(0, 0);
      wake("The note changed. Search again to find that section.");
    } else if (!event.persisted && info?.dataset.section && !location.hash) {
      document.getElementById(info.dataset.section)?.scrollIntoView();
    }
  });

  const recentPanel = document.querySelector(".home-recents");
  if (recentPanel) {
    const rows = recentReaders().slice(0, 6);
    const recentList = recentPanel.querySelector("ul");
    for (const row of rows) {
      const url = localUrl(row.href, "/");
      if (!url) continue;
      const item = document.createElement("li");
      const link = document.createElement("a");
      link.textContent = row.title;
      link.href = url.href;
      item.append(link);
      recentList.append(item);
    }
    recentPanel.hidden = !recentList.children.length;
  }

  function actions() {
    const reading = location.pathname === "/";
    return [
      { title: "Explore all notes", kind: "Command", href: "/workspace/graph" },
      { title: "Focus graph on this note", kind: "Command", href: graphLink()?.getAttribute("href"), available: Boolean(graphLink()) },
      { title: "Show outline", kind: "Command", run: () => showPanel(".contents-panel"), available: reading && Boolean(document.querySelector(".contents-panel")) },
      { title: "Show backlinks", kind: "Command", run: () => showPanel(".backlinks-panel"), available: reading && Boolean(document.querySelector(".backlinks-panel")) },
      { title: "Refresh notes", kind: "Command", run: refresh },
    ].filter((item) => item.available !== false);
  }

  function showPanel(selector) {
    const panel = document.querySelector(selector);
    panel.open = true;
    panel.querySelector("summary")?.focus();
    panel.scrollIntoView({ block: "nearest" });
  }

  async function refresh() {
    wake("Refreshing notes…");
    try {
      const response = await fetch("/workspace/refresh", { method: "POST" });
      if (!response.ok) {
        wake(await response.text());
        return;
      }
      if (window.pkmsNavigate) window.pkmsNavigate(location.href, { replace: true, reload: true });
      else location.reload();
    } catch {
      wake("Refresh failed. The previous notes are still available.");
    }
  }

  function scopeToken(query) {
    if (query.trimStart().startsWith(">")) return undefined;
    return Array.from(query.matchAll(tokens)).find(([token]) => scopeTokens.has(token.toLowerCase()));
  }

  function setScope(value) {
    const directive = scopeToken(input.value);
    if (directive) {
      const [token] = directive;
      input.value = (input.value.slice(0, directive.index) + input.value.slice(directive.index + token.length))
        .trimStart().replace(tokens, (word) => scopeTokens.has(word.toLowerCase()) ? "\\" + word : word);
    }
    searchScope = value;
    maximum = 30;
    queueSearch(0);
  }

  function indicateScope(value) {
    for (const button of scopes.children) {
      button.setAttribute("aria-pressed", String(button.dataset.scope === value));
    }
  }

  function updateScopes() {
    scopes.replaceChildren();
    for (const [value, label] of scopeOptions) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "workspace-button";
      button.dataset.scope = value;
      button.textContent = label;
      button.addEventListener("click", () => { setScope(value); input.focus(); });
      scopes.append(button);
    }
    indicateScope(searchScope);
  }
  updateScopes();
  window.addEventListener("pkms:navigate", () => {
    recordReader();
    workspaceStatus.hidden = true;
  });

  function open(query) {
    if (!palette.open) {
      origin = document.activeElement;
      palette.showModal();
      loadSources();
    }
    if (typeof query === "string") input.value = query;
    input.focus();
    if (typeof query !== "string") input.select();
    queueSearch(0);
  }

  async function loadSources() {
    if (sourcesLoaded) return;
    try {
      const response = await fetch("/workspace/sources");
      if (!response.ok) return;
      const names = await response.json();
      source.replaceChildren(new Option("All sources", ""),
        ...names.map((name) => new Option(name, name)));
      source.closest("label").hidden = !names.length;
      sourcesLoaded = true;
    } catch { /* Search still works with all sources. */ }
  }

  source.addEventListener("change", () => { maximum = 30; queueSearch(0); });

  document.addEventListener("click", (event) => {
    if (event.target.closest?.("[data-search-open]")) open();
  });

  document.addEventListener("keydown", (event) => {
    if (!event.repeat && !event.isComposing && event.ctrlKey && event.shiftKey
        && !event.altKey && !event.metaKey && event.code === "Space") {
      event.preventDefault();
      open();
    }
  });
  palette.addEventListener("close", () => {
    clearTimeout(timer);
    request?.abort();
    hidePreview();
    origin?.focus();
  });
  const contextLabel = context.closest("label");
  contextLabel.addEventListener("mousedown", (event) => event.preventDefault());
  contextLabel.addEventListener("click", (event) => {
    if (event.target === context) return;
    event.preventDefault();
    context.click();
  });
  context.addEventListener("change", () => {
    try { localStorage.setItem(contextKey, String(context.checked)); }
    catch { /* The checkbox still works without browser storage. */ }
    if (context.checked && !list.inert) list.children[selected]?.scrollIntoView({ block: "nearest" });
    updatePreview(list.inert ? undefined : results[selected]);
  });
  preview.addEventListener("click", (event) => {
    const link = event.target.closest("a[href]");
    if (link && !link.target && localUrl(link.getAttribute("href"), "/")
        && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) {
      palette.close();
    }
  });
  input.addEventListener("input", (event) => {
    maximum = 30;
    if (!event.isComposing) queueSearch(55);
  });
  input.addEventListener("compositionend", () => queueSearch(55));
  input.addEventListener("keydown", (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    if (["ArrowDown", "ArrowUp"].includes(event.key) && results.length) {
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? 1 : -1;
      select((selected + delta + results.length) % results.length);
    } else if (event.key === "Enter" && results[selected]) {
      event.preventDefault();
      activate(results[selected]);
    }
  });

  function queueSearch(delay) {
    clearTimeout(timer);
    request?.abort();
    hidePreview();
    list.inert = true;
    const directive = scopeToken(input.value);
    const scope = directive ? scopeTokens.get(directive[0].toLowerCase()) : searchScope;
    indicateScope(scope);
    source.disabled = scope === "Current" || scope === "Tags";
    const query = directive
      ? input.value.slice(0, directive.index) + input.value.slice(directive.index + directive[0].length)
      : input.value;
    timer = setTimeout(() => update(query.trimStart(), scope), delay);
  }

  async function update(query, scope) {
    if (!palette.open) return;
    const command = query.startsWith(">");
    if (command || (!query && scope === "All" && !source.value)) {
      const words = command ? query.slice(1).toLowerCase().trim().split(/\s+/) : [];
      const matching = actions().filter((row) => words.every((word) => row.title.toLowerCase().includes(word)));
      const recent = command ? [] : recentReaders();
      show([...recent, ...matching], false);
      return;
    }
    const localNote = location.pathname === "/" ? note() : undefined;
    if (scope === "Current" && !localNote) {
      show([], false);
      status.textContent = "Open a note to search within it.";
      return;
    }
    const controller = new AbortController();
    request = controller;
    const params = new URLSearchParams({ q: query, scope: scope === "Current" ? "All" : scope, limit: String(maximum) });
    if (scope === "Current") params.set("note", localNote);
    if (!source.disabled && source.value) params.set("source", source.value);
    try {
      const response = await fetch("/workspace/search?" + params, { signal: controller.signal });
      if (!response.ok) throw new Error("Search unavailable");
      const matches = await response.json();
      if (controller.signal.aborted || !palette.open) return;
      const more = matches.length === maximum && maximum < 100;
      show(matches, more);
    } catch (error) {
      if (error.name !== "AbortError") {
        show([], false);
        status.textContent = error.message;
      }
    }
  }

  function show(rows, more) {
    const previous = results[selected];
    results = more ? [...rows, { title: "Show more results", kind: "Search", run: () => {
      maximum = 100;
      queueSearch(0);
    } }] : rows;
    const same = results.findIndex((row) => previous && row.href === previous.href
      && row.title === previous.title && row.kind === previous.kind);
    list.replaceChildren();
    list.inert = false;
    for (const [index, row] of results.entries()) {
      const item = document.createElement("li");
      item.id = "launcher-row-" + index;
      item.setAttribute("role", "option");
      const title = document.createElement("span");
      title.className = "result-title";
      title.textContent = row.title;
      const kind = document.createElement("span");
      kind.className = "result-kind";
      kind.textContent = row.level
        ? (row.kind === "Heading" ? "Heading " + row.level : row.kind + " · Heading " + row.level)
        : row.kind;
      item.append(title, kind);
      if (row.context && row.context !== row.title) {
        const context = document.createElement("small");
        context.textContent = row.context;
        item.append(context);
      }
      if (row.excerpt?.length) {
        const excerpt = document.createElement("small");
        excerpt.className = "result-excerpt";
        for (const part of row.excerpt) appendText(excerpt, part.text, part.matched);
        item.append(excerpt);
      }
      item.addEventListener("click", () => activate(row));
      list.append(item);
    }
    const count = rows.length === 1 ? "1 result" : rows.length + " results";
    status.textContent = more ? "Showing " + rows.length + " matches" : rows.length ? count : "No matches";
    input.setAttribute("aria-expanded", String(Boolean(results.length)));
    select(same < 0 ? 0 : same, false);
  }

  function select(index, scroll = true) {
    selected = index;
    for (const [row, element] of Array.from(list.children).entries()) {
      element.setAttribute("aria-selected", String(row === index));
    }
    const item = list.children[index];
    if (item) {
      input.setAttribute("aria-activedescendant", item.id);
      if (scroll) item.scrollIntoView({ block: "nearest" });
    } else {
      input.removeAttribute("aria-activedescendant");
    }
    updatePreview(results[index]);
  }

  function appendText(parent, text, matched = false) {
    if (!text) return;
    if (matched) {
      const mark = document.createElement("mark");
      mark.textContent = text;
      parent.append(mark);
    } else {
      parent.append(text);
    }
  }

  function highlightContext(root, terms, caseSensitive) {
    if (!terms?.length) return;
    const word = "[\\p{Alphabetic}\\p{Number}+_#]";
    const patterns = terms.map(({ value, whole_word }) => {
      const literal = value.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&");
      return new RegExp(whole_word ? "(?<!" + word + ")" + literal + "(?!" + word + ")" : literal,
        caseSensitive ? "gu" : "giu");
    });
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const blockSelector = "p,h1,h2,h3,h4,h5,h6,li,pre,td,th,summary,figcaption,div";
    let current, nodes = [];
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (node.parentElement?.closest(".katex, [aria-hidden=true]")) continue;
      const block = node.parentElement?.closest(blockSelector);
      if (block !== current) {
        highlightTextNodes(nodes, patterns);
        current = block;
        nodes = [];
      }
      nodes.push(node);
    }
    highlightTextNodes(nodes, patterns);
  }

  function highlightTextNodes(nodes, patterns) {
    const text = nodes.map((node) => node.data).join("");
    const matches = patterns.flatMap((pattern) => Array.from(text.matchAll(pattern),
      (match) => [match.index, match.index + match[0].length]));
    matches.sort((a, b) => a[0] - b[0]);
    const ranges = [];
    for (const [start, end] of matches) {
      const last = ranges.at(-1);
      if (last && start <= last[1]) last[1] = Math.max(last[1], end);
      else ranges.push([start, end]);
    }

    let offset = 0, index = 0;
    for (const node of nodes) {
      const end = offset + node.data.length;
      if (ranges[index]?.[0] < end) {
        const replacement = document.createDocumentFragment();
        let cursor = offset;
        while (ranges[index]?.[0] < end) {
          const [from, to] = ranges[index];
          const start = Math.max(offset, from);
          if (cursor < start) appendText(replacement, text.slice(cursor, start));
          cursor = Math.min(end, to);
          appendText(replacement, text.slice(start, cursor), true);
          if (to > end) break;
          index++;
        }
        appendText(replacement, text.slice(cursor, end));
        node.replaceWith(replacement);
      }
      offset = end;
    }
  }

  function hidePreview() {
    previewRequest?.abort();
    preview.hidden = true;
    preview.replaceChildren();
  }

  function updatePreview(row) {
    hidePreview();
    if (!context.checked || !row || row.kind === "Command") return;
    const url = localUrl(row.href, "/");
    if (!url?.search) return;
    const controller = new AbortController();
    previewRequest = controller;
    setTimeout(async () => {
      if (controller.signal.aborted) return;
      try {
        const response = await fetch("/workspace/context" + url.search, { signal: controller.signal });
        if (!response.ok) throw new Error("Context unavailable");
        const html = await response.text();
        if (controller.signal.aborted) return;
        const body = document.createElement("template");
        body.innerHTML = html;
        body.content.querySelectorAll("[id]").forEach((element) => element.removeAttribute("id"));
        highlightContext(body.content, row.highlights, row.case_sensitive);
        preview.replaceChildren(body.content);
        if (!preview.textContent.trim() && !preview.querySelector("img")) {
          preview.textContent = "No content.";
        }
      } catch {
        if (controller.signal.aborted) return;
        preview.textContent = "Context unavailable.";
      }
      preview.scrollTop = 0;
      preview.hidden = false;
    }, 150);
  }

  function activate(row) {
    if (list.inert) return;
    if (row.kind === "Tag") {
      const untouched = input.value.trimEnd().match(/^(.*\s)#[^\s]*$/)?.[1] ?? "";
      input.value = untouched + row.title + " ";
      setScope("All");
      input.focus();
      return;
    }
    if (row.kind === "Search") { row.run(); return; }
    palette.close();
    if (row.run) row.run();
    else {
      const url = localUrl(row.href, "/") || localUrl(row.href, "/workspace/graph");
      if (url) (window.pkmsNavigate || ((href) => location.assign(href)))(url.href);
    }
  }

  document.querySelector(".workspace-home [data-search-open]")?.focus();
})();
