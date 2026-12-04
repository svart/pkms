# Crate: pkms-web

`crates/pkms-web` owns project document discovery and the local viewer used
by `pkms serve`. It provides a browser reader, launcher, and interactive graph
through a foreground HTTP server. Loopback routes share a versioned in-memory
snapshot. The embedded RAG reader uses the rendering facade.

## Responsibilities

- Load the current graph and source at startup through `pkms-org`. Replace
  the standalone workspace generation when discovered Org files change or
  the reader requests a refresh. In project mode the equivalent generation
  owns the discovered documents, their root-relative links, diagnostics, and
  optional relation index.
- Expose the project inventory, link checks, text search, links, and backlinks
  for headless `pkms project` commands.
- Render linked workspaces from the umbrella crate's `LinkedView` adapter
  using source-qualified destinations.
- Resolve the initial Org target from UUID, path, or title, or a standalone Org
  or Markdown target from any readable file path.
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
| `serve/project.rs` | Project discovery, link resolution, and relation index. |
| `serve/project/cli.rs`, `serve/project/linked.rs` | Headless project queries and source-aware document projection for the linked viewer. |
| `serve/navigation.rs` | Search ranking, destinations, and graph projection. |
| `serve/workspace.rs`, `serve/workspace-nav.js` | Workspace HTML and same-document reader/graph navigation. |
| `serve/palette.js`, `serve/graph.js` | Launcher and lazy graph interactions, including tab-local layout restoration. |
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
- File targets must resolve under the database root; attachment targets must
  resolve under supported org-attach roots.
- Internal `id:` links navigate through the viewer instead of exposing raw
  filesystem paths.
- External files are served only when they match the canonical startup target;
  arbitrary external `file=` query paths remain unavailable.
- Markdown assets must be declared by an allowed Markdown source. Relative
  targets resolve from that source file's directory; absolute targets resolve
  as written.

## Boundaries

`pkms-web` uses `pkms-org` for Org and `pkms-md` for Markdown parsing. It must not depend on `pkms`,
`pkms-db`, `pkms-rag`, or `pkms-task`. CLI parsing and the editor-opening
callback live in the umbrella crate.

## Related Docs

- [Web Viewer](../web.md)
- [Command Reference](../commands.md#navigation)
- [Architecture](../architecture.md)
- [Development](../development.md#feature-specific-checks)
