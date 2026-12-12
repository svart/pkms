# Crate: pkms-web

`crates/pkms-web` owns the local viewer used
by `pkms serve`. It provides a browser reader, launcher, and interactive graph
through a foreground HTTP server. Loopback routes share a versioned in-memory
snapshot. The embedded RAG reader uses the same catalog and routes. A result
opens its Org source line or Markdown section, with the original source line
available to the editor.

## Responsibilities

- Render the mixed project catalog from the umbrella crate's `LinkedView`
  adapter. Refresh discovered documents, links, and diagnostics in one
  generation using source-qualified destinations.
- Display the initial project document or section selected by the CLI.
  Render an explicitly opened external Org or Markdown file directly.
- Render org content to HTML, including headings, lists, tables, planning
  badges, tags, source blocks, persisted Babel result panels, inline formatting,
  formulas, and links.
- Render Markdown through `pulldown-cmark`, highlight language-tagged fenced
  code through Syntect, and escape raw HTML. Project and linked sources can
  supply graph backlinks and previews.
- Render Org files outside the graph with the normal Org renderer while omitting
  backlinks, UUID/tag metadata, and preview UI.
- Serve internal note navigation, note previews, local declared file links,
  declared attachment links, Markdown-relative and absolute declared files,
  static assets, fonts, CSS, and JavaScript.
- Provide the "Open in Emacs" route through a callback supplied by the umbrella
  crate.
- Keep the viewer foreground-only and free of persistent derived state.

## Main Modules

| Module | Purpose |
|--------|---------|
| `lib.rs` | Narrow public viewer config, request, startup, and serving facade. |
| `serve/mod.rs` | Private viewer module wiring and shared page assets. |
| `serve/http.rs` | HTTP request routing and response handling. |
| `serve/project.rs` | Project document links, relation panels, and asset responses. |
| `serve/navigation.rs` | Search ranking, destinations, and graph projection. |
| `serve/workspace.rs`, `serve/workspace-nav.js` | Workspace HTML and same-document reader/graph navigation. |
| `serve/palette.js`, `serve/graph.js` | Launcher and lazy graph interactions, including tab-local layout restoration. |
| `serve/graph-worker.js`, `serve/graph-layout.wasm` | Browser layout worker and embedded release of the Rust `pkms-web-layout` crate. |
| `serve/graph-renderer.js` | Spatial queries, overview aggregation and large graph drawing. |
| `serve/vendor/d3-force.js` | Offline 2D force simulation. Its version and dependency notices are in `serve/vendor/D3-LICENSES.txt`. |
| `serve/page.rs` | Page shell, panels, backlinks, preview hooks, and note layout. |
| `pkms-md` | Shared Markdown parser options, heading metadata, and declared link and image targets. |
| `serve/markdown_html.rs` | Markdown HTML rendering, link rewriting, and reader anchors. |
| `serve/org_html.rs` | Org-to-HTML rendering entry point. |
| `serve/org_html/blocks.rs` | Block-level org rendering. |
| `serve/org_html/lists.rs` | List rendering. |
| `serve/org_html/results.rs` | Persisted Babel result recognition and rendering. |
| `serve/inline.rs` | Inline links, text formatting, math, and encoding helpers. |
| `serve/highlight.rs` | Syntect source highlighting and CSS. |
| `serve/assets.rs` | Font and static asset serving. |
| `serve/page.js` | Browser interactions for panels, previews, and open actions. |
| `serve/theme.js` | Browser theme preference and toggle. |
| `serve.css` | Viewer styling and bundled font declarations. |

## Invariants

- `pkms serve` must be compiled only when the umbrella crate enables the
  `web` feature.
- The server and its note monitor live in the foreground process. The
  monitor checks the discovered file inventory and reparses only after it
  changes. Derived state stays in memory.
- Local `file:` and `attachment:` targets are served only when the rendered
  note declares the exact link.
- Project assets must resolve under the owning project's root. Attachment
  targets must resolve under supported org-attach roots.
- Internal `id:` links navigate through the viewer instead of exposing raw
  filesystem paths.
- External files are served only when they match the canonical startup target;
  arbitrary external `file=` query paths remain unavailable.
- Markdown assets must be declared by an allowed Markdown source. Relative
  targets resolve from that source file's directory; absolute targets resolve
  as written.

## Boundaries

`pkms-web` uses `pkms-db` for the mixed inventory and resolved links,
`pkms-org` for Org graphs, and `pkms-md` for Markdown parser events.

## Related Docs

- [Web Viewer](../web.md)
- [Command Reference](../commands.md#navigation)
- [Architecture](../architecture.md)
- [Development](../development.md#feature-specific-checks)
