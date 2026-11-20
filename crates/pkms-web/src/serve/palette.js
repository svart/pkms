(() => {
  const palette = document.querySelector(".launcher");
  const input = document.getElementById("launcher-query");
  const list = document.getElementById("launcher-results");
  const status = palette.querySelector(".launcher-status");
  const preview = palette.querySelector(".launcher-preview");
  const scopes = palette.querySelector(".launcher-scopes");
  const workspaceStatus = document.querySelector("body > .workspace-status");
  const note = () => document.getElementById("workspace-note")?.dataset.note;
  const graphLink = () => document.querySelector("[data-current-graph]");
  const recentKey = "pkms-reader-recent";
  let origin, timer, request, selected, results = [];
  let previewRequest;
  let searchScope = "All";
  let maximum = 30;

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
  function recordReader() {
    if (location.pathname === "/" && note()) {
      const href = location.pathname + location.search + location.hash;
      const title = document.querySelector("main h1")?.textContent;
      const old = readSession(recentKey, []);
      writeSession(recentKey, [{ title, href, kind: "Recent" }, ...old.filter((row) => row.href !== href)].slice(0, 12));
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
    const rows = readSession(recentKey, []).slice(0, 6);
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

  function setScope(value) {
    searchScope = value;
    maximum = 30;
    for (const button of scopes.children) {
      button.setAttribute("aria-pressed", String(button.dataset.scope === value));
    }
    queueSearch(0);
  }

  function updateScopes() {
    const scopeLabels = [["All", "All"], ["Note", "Notes"], ["Heading", "Headings"], ["Text", "Text"], ["Tags", "Tags"]];
    if (location.pathname === "/" && note()) scopeLabels.push(["Current", "In this note"]);
    if (!scopeLabels.some(([value]) => value === searchScope)) searchScope = "All";
    scopes.replaceChildren();
    for (const [value, label] of scopeLabels) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "workspace-button";
      button.dataset.scope = value;
      button.textContent = label;
      button.setAttribute("aria-pressed", String(value === searchScope));
      button.addEventListener("click", () => { setScope(value); input.focus(); });
      scopes.append(button);
    }
  }
  updateScopes();
  window.addEventListener("pkms:navigate", () => {
    recordReader();
    updateScopes();
    workspaceStatus.hidden = true;
  });

  function open(query) {
    if (!palette.open) {
      origin = document.activeElement;
      palette.showModal();
    }
    if (typeof query === "string") input.value = query;
    input.focus();
    if (typeof query !== "string") input.select();
    queueSearch(0);
  }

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
    timer = setTimeout(update, delay);
  }

  async function update() {
    if (!palette.open) return;
    const query = input.value.trimStart();
    const command = query.startsWith(">");
    if (command || (!query && searchScope !== "Tags")) {
      const words = command ? query.slice(1).toLowerCase().trim().split(/\s+/) : [];
      const matching = actions().filter((row) => words.every((word) => row.title.toLowerCase().includes(word)));
      const recent = command || searchScope !== "All" ? [] : readSession(recentKey, []);
      show([...recent, ...matching], false);
      return;
    }
    const controller = new AbortController();
    request = controller;
    const params = new URLSearchParams({ q: query, scope: searchScope === "Current" ? "All" : searchScope, limit: String(maximum) });
    if (searchScope === "Current" && note()) params.set("note", note());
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
      kind.textContent = row.kind;
      item.append(title, kind);
      if (row.context && row.context !== row.title) {
        const context = document.createElement("small");
        context.textContent = row.context;
        item.append(context);
      }
      if (row.snippet) {
        const snippet = document.createElement("small");
        snippet.className = "result-snippet";
        highlight(snippet, row.snippet, row.highlights);
        item.append(snippet);
      }
      item.addEventListener("click", () => activate(row));
      list.append(item);
    }
    status.textContent = rows.length ? (more ? "Showing " + rows.length + " matches" : rows.length + " results") : "No matches";
    input.setAttribute("aria-expanded", String(Boolean(results.length)));
    select(same < 0 ? 0 : same, false);
  }

  function highlight(target, value, ranges) {
    const chars = Array.from(value);
    let offset = 0;
    for (const [start, end] of ranges ?? []) {
      if (start < offset || end <= start || end > chars.length) continue;
      target.append(chars.slice(offset, start).join(""));
      const mark = document.createElement("mark");
      mark.textContent = chars.slice(start, end).join("");
      target.append(mark);
      offset = end;
    }
    target.append(chars.slice(offset).join(""));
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

  function hidePreview() {
    previewRequest?.abort();
    preview.hidden = true;
    preview.replaceChildren();
  }

  function updatePreview(row) {
    hidePreview();
    if (!row || row.kind === "Command" || row.kind === "Tag" || !row.href) return;
    if (!matchMedia("(min-width: 760px)").matches && !row.snippet) return;
    if (row.snippet) {
      preview.hidden = false;
      highlight(preview, row.snippet, row.highlights);
      return;
    }
    const id = localUrl(row.href, "/")?.searchParams.get("id");
    if (!id) return;
    const controller = new AbortController();
    previewRequest = controller;
    setTimeout(async () => {
      if (controller.signal.aborted) return;
      try {
        const response = await fetch("/preview?" + new URLSearchParams({ id }), { signal: controller.signal });
        if (!response.ok) return;
        const text = await response.text();
        if (controller.signal.aborted) return;
        const parsed = new DOMParser().parseFromString(text, "text/html");
        preview.textContent = parsed.querySelector(".note-body, .preview-body")?.textContent?.trim().slice(0, 700)
          || parsed.body.textContent.trim().slice(0, 700);
        preview.hidden = !preview.textContent;
      } catch { /* The result is available whenever its preview is unavailable. */ }
    }, 180);
  }

  function activate(row) {
    if (list.inert) return;
    if (row.kind === "Tag") {
      searchScope = "All";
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
