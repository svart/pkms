// Keep the graph in this document while the reader changes around it.
(() => {
  const graphPath = "/workspace/graph";
  const readerSelector = "body > :is(main:not(.graph-workspace), .note-panels, #note-preview, #workspace-note)";
  const recentKey = "pkms-workspace-last-reader";
  let graphElement = document.querySelector(".graph-workspace");
  let graphMount, graph;
  let readerUrl = location.pathname === "/" ? location.href : "";
  let readerTitle = readerUrl ? document.title : "";
  let currentUrl = location.href;
  let navigation;
  let requestNumber = 0;
  let lastRead = new URL(location.href).search && readerUrl ? readerUrl : "";
  let lastScroll = window.scrollY;
  try { lastRead ||= sessionStorage.getItem(recentKey) || ""; } catch { /* Storage is optional. */ }
  history.scrollRestoration = "manual";

  function localPage(value) {
    try {
      const url = new URL(value, location.href);
      return url.origin === location.origin && (url.pathname === graphPath || url.pathname === "/") ? url : null;
    } catch {
      return null;
    }
  }

  async function getDocument(url, signal) {
    const response = await fetch(url, { signal });
    if (!response.ok) throw new Error(await response.text());
    return new DOMParser().parseFromString(await response.text(), "text/html");
  }

  function loadScript(source) {
    return new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = source;
      script.onload = resolve;
      script.onerror = reject;
      document.head.append(script);
    });
  }

  function getGraph() {
    graphMount ??= (async () => {
      if (!graphElement) {
        const page = await getDocument(graphPath);
        graphElement = page.querySelector(".graph-workspace");
        graphElement.hidden = true;
        document.body.prepend(graphElement);
      }
      const { mountGraph } = await import("/workspace/graph.js");
      graph = await mountGraph(graphElement);
      return graph;
    })().catch((error) => {
      graphMount = undefined;
      throw error;
    });
    return graphMount;
  }

  function rememberReader(url) {
    if (url.search) {
      lastRead = url.href;
      try { sessionStorage.setItem(recentKey, lastRead); } catch { /* Storage is optional. */ }
    }
  }

  async function navigate(value, { pop = false, replace = false, reload = false } = {}) {
    const url = localPage(value);
    if (!url) return;
    const sequence = ++requestNumber;
    navigation?.abort();
    navigation = new AbortController();
    const showGraph = url.pathname === graphPath;
    const wasGraph = document.body.classList.contains("pkms-graph-visible");
    const restoreReader = wasGraph && url.href === readerUrl;
    if (!wasGraph && !pop && currentUrl === location.href) {
      lastScroll = window.scrollY;
      history.replaceState({ ...history.state, scroll: lastScroll }, "");
    }
    try {
      if (showGraph) {
        await getGraph();
        if (sequence !== requestNumber) return;
        graphElement.hidden = false;
        document.body.classList.add("pkms-graph-visible");
        graph.show(url.searchParams.get("focus"), (lastRead && localPage(lastRead)?.href) || "/", pop);
        document.title = "Graph · PKMS";
      } else {
        if (url.href !== readerUrl || reload) {
          if (!window.pkmsInitReader) await loadScript("/workspace/reader.js");
          const page = await getDocument(url, navigation.signal);
          if (sequence !== requestNumber) return;
          const reader = page.querySelectorAll(readerSelector);
          if (!reader.length) throw new Error("Reader unavailable");
          window.pkmsDisposeReader?.();
          document.querySelectorAll(readerSelector).forEach((element) => element.remove());
          document.body.prepend(...reader);
          readerUrl = url.href;
          readerTitle = page.title;
        }
        if (graphElement) {
          graphElement.hidden = true;
          graph?.hide();
        }
        if (sequence !== requestNumber) return;
        document.body.classList.remove("pkms-graph-visible");
        document.body.classList.toggle("workspace-shell", Boolean(document.querySelector(".workspace-home")));
        document.title = readerTitle;
        rememberReader(url);
      }
      if (!pop && url.href !== location.href) {
        if (replace) history.replaceState({}, "", url);
        else history.pushState({}, "", url);
      }
      currentUrl = location.href;
      if (!showGraph) {
        window.pkmsDisposeReader?.();
        window.pkmsDisposeReader = window.pkmsInitReader?.();
        const info = document.getElementById("workspace-note");
        const scroll = pop ? history.state?.scroll : restoreReader ? lastScroll : undefined;
        const anchor = info?.dataset.stale !== "true" ? url.hash.slice(1) || info?.dataset.section : "";
        if (Number.isFinite(scroll)) window.scrollTo(0, scroll);
        else if (anchor) document.getElementById(anchor)?.scrollIntoView();
        else window.scrollTo(0, 0);
      }
      window.dispatchEvent(new Event("pkms:navigate"));
    } catch (error) {
      if (sequence === requestNumber && error.name !== "AbortError") {
        location.assign(url.href);
      }
    }
  }

  window.pkmsNavigate = navigate;
  document.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    const anchor = event.target.closest?.("a[href]");
    if (!anchor || anchor.hasAttribute("download") || anchor.target) return;
    const url = localPage(anchor.href);
    if (!url || (url.hash && url.pathname === location.pathname && url.search === location.search)) return;
    event.preventDefault();
    navigate(url.href);
  });
  window.addEventListener("popstate", () => navigate(location.href, { pop: true }));
  if (location.pathname === graphPath) navigate(location.href, { pop: true });
  else rememberReader(new URL(location.href));
})();
