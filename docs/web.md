# Browser Navigation

`pkms serve` opens a local browser workspace for searching, reading, and exploring
Org notes. Build it with the `web` feature.

## Build and Run

Run from a checkout:

```bash
cargo run --features web -- --project ~/Documents/org serve --open
cargo run --features web -- --project ~/Documents/org serve "Project Alpha"
cargo run --features web -- --project ~/Documents/org serve docs/project-alpha.md
```

Or install a binary with the web feature:

```bash
cargo install --path crates/pkms --features web
pkms serve "Project Alpha"
```

Bind settings:

```bash
pkms serve <uuid-or-title> --host 127.0.0.1 --port 8765
pkms serve <uuid-or-title> --port 0
```

If the requested port is in use, the viewer tries higher ports in order.
After port 65535 it wraps to 1024 and tries the remaining unprivileged ports.
This applies to the default port and to an explicit `--port` value.
`--port 0` asks the OS for a free port. On startup, text output prints the URL
with the port that was bound.

JSON output prints the same startup event in structured form:

```bash
pkms serve <target> --output-format json
```

`--open` opens the startup URL in the default browser once the server is
ready (`xdg-open` on Linux, `open` on macOS, `cmd /C start` on Windows):

```bash
pkms serve <uuid-or-title> --open
```

If no browser opener is available, the server prints a warning to stderr and
keeps serving.

The process stays in the foreground until interrupted. With no target, the
startup URL opens the global graph with no document selected. The project
viewer binds to loopback. Its reader, search, preview, and graph use the same
Org and Markdown catalog as the CLI. From the graph, open a document by
double-clicking its node or using **Search**.

Graph preferences are shared between loopback viewer instances, including
instances that bind different ports. The default profile can import the old
browser settings from the first origin where it finds them. Use
`pkms serve --settings-profile review` for a separate, named set of graph
preferences. Profiles are stored in the user's config directory under
`pkms/graph/`. Refresh an open viewer to load changes saved by another instance.

## Browse linked sources

```bash
pkms --project ~/Documents/org serve --open
pkms --project ~/Documents/org serve all-scenario:docs/guide.md
```

The viewer uses the workspace's recursive imports on loopback. Its reader,
search results, backlinks, and graph use source-qualified file addresses.
The search launcher and graph settings each have a **Source** selector.
These selectors narrow the displayed results or nodes. Links can still open
any visible source in the active workspace.
The links in Org and Markdown documents resolve within the selected inventory.
Citation text is displayed when its evidence document is visible. The view
refreshes when files in its sources change. Restart the server after changing
workspace configuration. See [linked workspace configuration](configuration.md#linked-workspaces).

## Browse a project

For the one-shot CLI commands and project RAG, see [Project documentation](project.md).

```bash
pkms --project . serve --open
pkms --project /path/to/project serve docs/guide.md --open
```

Select a root explicitly with `--project` or run from a directory with a local
`.pkms.toml`. With no starting document the viewer opens the graph. The optional
starting document accepts the same file, title, Org ID, or section as `get`.

The workspace discovers Org and Markdown recursively, including in directories
without Git. It skips hidden entries, common build directories, and files
excluded by local `.gitignore` or `.ignore` rules. An in-project symlink to a
discovered document resolves as an alias of that document. Each visible file
has a graph node and a stable root-relative address. Org headings with IDs
are connected to their parent in the graph. Search matches paths, titles,
headings, and text, and supports Org aliases and tag filters.

Relative Markdown and Org links open in the reader with backlinks and support hover previews. Markdown
heading slugs and explicit heading IDs, Org headline searches (`::*Heading`),
custom IDs (`::#custom-id`), line targets (`::12`), and regular-expression searches
(`::/^:KEY: example$/`) navigate to their matching section or line. Org `id:`
links resolve declared file and heading IDs. Local files are available to the
browser when the source document declares the link and the canonical target
is inside the project. Local PDFs support `#page=5` and Org's `::5` syntax.

The project diagnostics are available as JSON from
`/workspace/project-diagnostics` on the printed server address. The response
lists the source, target, and reason for each unresolved project link or
unavailable index entry. The workspace updates as discovered files change.

### Add a project relation index

An optional `.pkms-graph.json` in the project root adds directed citations and
bibliography relationships. A minimal index looks like this:

```json
{
  "version": 1,
  "documents": [
    {"path": "article/manuscript.tex", "title": "Manuscript"},
    {"path": "references/source.org", "bibliography_only": true}
  ],
  "edges": [
    {
      "source": "references/primary.org",
      "target": "references/source.org",
      "kind": "bibliography",
      "evidence": {"path": "references/primary.org", "line": 12, "text": "Bibliography item 4"}
    }
  ]
}
```

Paths are relative to the project root. Use `documents` to override a title,
register an additional UTF-8 `.tex`, `.bib`, `.txt`, or `.html` source, or
mark a bibliography-only node. Additional source formats appear as escaped
text. Use `edges` for `citation` and `bibliography` relationships. Multiple
records for the same pair and kind retain each occurrence in the reader and
appear as one relationship in the graph. Evidence is optional and links
to its source location when available.

In **Graph settings → Links**, **Project index** includes the
index in the graph. Turn it off to browse the ordinary document graph.
**Biblio links** reveals dashed bibliography edges and
bibliography-only nodes while the index is enabled. Indexed documents and
recorded evidence remain available through the reader and search.

## Search and explore

Press **Ctrl+Shift+Space** or select **Search** to open the launcher. Type
part of a title, heading, tag, or phrase. Use the arrow keys to select a
result, Enter to open it, and Escape to return to the reader.

| Input | Result |
| --- | --- |
| `routing` | Search titles, aliases, headings, tags, and note text together. |
| `Routing` | Match this capitalization in titles, aliases, headings, tags, and note text. |
| `4ac1657d-c10c-4c1a-86ff-3ee49be5326d` | Find an Org note by its full `:ID:` within the active search scope. |
| `#network routing` | Search for routing in destinations tagged network. Multiple tags combine with AND. |
| `title:routing`, `heading:routing`, `text:routing` | Limit a query to one field. The launcher also provides scope buttons. |
| `@all`, `@notes`, `@headings`, `@text`, `@tags`, `@local` | Select All, Notes, Headings, Text, Tags, or In this note. The first scope token sets the scope. Later tokens are searched as text. |
| `text:"routing table"` | Find the phrase in text. |
| `> refresh` | Refresh the current view immediately. |

Search covers readable documents in the active scope. Org notes without IDs
appear in search. Each destination appears once, and heading
results show the Org heading level. A multi-word search requires every word
in a single title, alias, heading, or paragraph. A blank line separates
paragraphs. Search ignores case until the query contains an uppercase letter.
Single-word searches accept partial matches, and lowercase searches also
accept typos. Full note IDs match regardless of case.
Text matches show a short excerpt with the matching words highlighted.
Select **Context** below the results to render the selected note or heading
subtree with matching words highlighted. The browser remembers this setting.
The project graph uses documents and Org heading IDs to show references and
heading containment. Project and linked-workspace graphs show one node per
canonical document.

On first opening a smaller graph, the viewer gives disconnected components
separate space. For complex connected components it groups communities into
larger regions and uses a time-bounded search to reduce crossings between
them. It draws that initial placement as soon as it is ready, then moves
nodes on screen as the worker applies the saved physics settings. With
reduced motion enabled, it draws the initial and settled positions.
When WebAssembly is available, the worker uses it for the repulsion traversal.

At 10,000 visible nodes the viewer switches to a multilevel force layout
in a WebAssembly worker. The browser groups nearby nodes into circles
when zoomed out. Hover over a circle to see its node count. Click it to
zoom in. Each group contributes its four strongest connections per link
type to the overview. Zoom in to inspect individual links and directions.
These circles depend on screen scale and position. The **Groups** color
setting uses graph connectivity.

The browser uses WebGL2 for large graphs when available and Canvas 2D
otherwise. If the browser cannot load WebAssembly, the worker uses the
same JavaScript layout as smaller graphs. Layout and drawing run locally
in the browser. The viewer still downloads the full graph before filtering.

Select the **Focus graph** icon to open the fullscreen graph and highlight the
current note's links. A single click highlights a node's neighborhood and fits
it to the canvas. Its name appears at the top. Double-click opens the note.
Click another node to move the highlight, or click an edge or empty space to
clear it. Drag a node to move it while its links respond to the physics. Drag
the background to pan. **Neighbors** moves the camera to the highlighted
neighborhood and dims the surrounding graph. **Full graph** fits the whole
canvas. Use the left arrow to return to the most recently viewed note.

**Graph settings** defaults to notes and subnotes, with daily notes hidden.
Toggle **Show daily notes** to include notes in `daily/` or `dailies/` directory
components. The browser remembers these choices and the theme. The graph uses
org-roam-ui-style 2D forces.

Under **Links**, the swatches open a color dialog for ordinary links, project
index links, or bibliography links. Use the picker or enter `#RRGGBB` or
three RGB values separated by commas. **Default** selects the theme color.
**Apply** saves the choice and **Cancel** discards the draft.
**Arrows** controls direction markers on the graph. The browser remembers the
colors, arrows, and project index switch. The bibliography layer starts hidden
in each workspace.

Under **Node coloring**, choose **Degree** to color by the number of
connections or **Groups** to give densely connected sets of nodes a shared
color. Nodes with no connections to other nodes appear gray in Groups mode.
Groups use the links included by the current graph settings, so changing
which nodes are shown can change the groups. The browser remembers your
choice and defaults to Degree.

Settings apply immediately. Select **Graph settings** again or press Escape to
close the panel. Under **Navigation**, adjust **Scroll zoom sensitivity** to
change how much the graph zooms when you scroll. It defaults to 25% and the
browser remembers your choice.

The **Physics** sliders adjust repulsion between nodes, the pull of links,
gravity toward the center, and how quickly the motion settles. Changes
preview on the current graph and are saved in the browser. **Reset physics**
restores the original force settings.

Under **Node names**, set the minimum zoom for labels or choose **Always**.
Set how many characters to keep before longer labels gain a trailing `...`.
Hovering over a draggable node outlines it and highlights its label at any
zoom. The highlighted label appears above the node when there is room and
below the cursor near the top edge. The browser saves both settings.

## What It Renders

- The selected Org note or Markdown file body.
- The `:ID:` beneath each Org heading that defines one.
- Internal `id:` links as viewer navigation.
- Backlinks and table of contents panels, collapsed by default.
- A theme button in the note header. The moon switches to dark mode, and the
  sun switches to light mode. The viewer follows the system theme until you
  toggle it. The browser remembers your choice for the same address and port.
- Hover previews for internal note links.
- Org tables, lists, tags, TODO states, priorities, planning badges, inline
  markup, source blocks, syntax highlighting, and static KaTeX formula HTML.
  Rectangular `table.el` tables render as one table, with wrapped lines joined
  within each cell. Inline formulas follow the surrounding text size.
- Persisted Org Babel results as result panels paired with their source blocks.
  Fixed-width output drops Org's leading colon marker, while tables, lists,
  links, drawers, and wrapped results retain their rendered Org shape. The
  viewer displays results already stored in the note; it does not execute code
  or imply that a result is current.
- Backtick-delimited text in Org files uses the same inline-code styling as
  tilde-delimited text.
- Fenced Markdown source blocks use Syntect highlighting when they declare a
  language, including language identifiers such as `c++`.
- Free-standing `http://` and `https://` URLs after org links are resolved.
- An Emacs logo button labeled **Open in Emacs** on hover and keyboard focus.
  It uses the same default editor as `task open`. The icon from GNU Emacs is
  distributed under the [GPL-3.0-or-later asset license](../crates/pkms-web/src/serve/LICENSE-Emacs-Icon.txt).

The viewer uses CommonMark plus tables, footnotes, strikethrough, and task
lists for Markdown. It displays raw HTML as text. Use an explicit startup
path to read an external `.org`, `.md`, or `.markdown` file. That reader shows the
contents and can open the file in Emacs at line 1. The server exposes one
external file, and the URL cannot select a different external file.

## Local File and Attachment Links

The project viewer serves a local file or attachment when the current
document declares its link and the canonical target is within the owning
root. Org attachments resolve within the supported org-attach directories.
Markdown paths resolve from the containing file. For an explicitly opened
external Markdown file, declared relative and absolute local links resolve
from that file or as written.

## Architecture Notes

On a loopback bind, `pkms serve` loads an in-memory snapshot for the reader,
search, and graph. Its foreground monitor watches the discovered files in the
active scope and publishes a new snapshot after changes. The browser checks
for revisions while the graph is visible. It starts from the existing node
positions, gives the graph a small nudge, and redraws as the nodes settle.
With reduced motion enabled, the browser shows the settled layout directly.
Reader navigation preserves the loaded graph in the same document. The canvas
backing buffer and active physics worker are released while reading.

Project and linked-project viewers require loopback. Passing an explicit Org
or Markdown file outside the selected projects opens a standalone reader for
that file. Its navigation is limited to the document and its declared assets.
The editor launch requires loopback.

CLI parsing and the editor callback live in the umbrella `pkms` crate. HTTP
routing, note rendering, static assets, previews, KaTeX, Syntect, and page
assets live in `pkms-web`.

## Related Docs

- [Command Reference](commands.md#navigation)
- [pkms-web crate](crates/pkms-web.md)
- [Architecture](architecture.md)
