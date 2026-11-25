# Browser Navigation

`pkms serve` opens a local browser workspace for searching, reading, and exploring
Org notes. Build it with the `web` feature.

## Build and Run

Run from a checkout:

```bash
cargo run --features web -- --db ~/Documents/org serve --open
cargo run --features web -- --db ~/Documents/org serve "Project Alpha"
cargo run --features web -- --db ~/Documents/org serve docs/project-alpha.md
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

`--port 0` asks the OS for a free port. On startup, text output prints the URL.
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
startup URL opens the global graph with no note selected. Use a loopback bind
for this mode. From the graph, open a note by double-clicking a node or using
**Search**.

## Search and explore

Press **Ctrl+Shift+Space** or select **Search** to open the launcher. Type
part of a title, heading, tag, or phrase. Use the arrow keys to select a
result, Enter to open it, and Escape to return to the reader.

| Input | Result |
| --- | --- |
| `routing` | Search titles, aliases, headings, tags, and note text together. |
| `#network routing` | Search for routing in destinations tagged network. Multiple tags combine with AND. |
| `title:routing`, `heading:routing`, `text:routing` | Limit a query to one field. The launcher also provides scope buttons. |
| `@all`, `@notes`, `@headings`, `@text`, `@tags`, `@local` | Select All, Notes, Headings, Text, Tags, or In this note. The first scope token sets the scope. Later tokens are searched as text. |
| `text:"routing table"` | Find the phrase in text. |
| `> refresh` | Refresh the current view immediately. |

Search covers readable Org files in the configured discovery scope. Notes
without IDs appear in search. Each destination appears once, and heading
results show the Org heading level. A multi-word search requires every word
in a single title, alias, heading, or paragraph. A blank line separates
paragraphs. Single-word searches still accept partial matches and typos.
Text matches show a short excerpt with the matching words highlighted.
Select **Context** below the results to render the selected note or heading
subtree with matching words highlighted. The browser remembers this setting.
The graph uses the IDs of notes and headings to show references and heading
containment.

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
org-roam-ui-style 2D forces and plain links.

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
  Inline formulas follow the surrounding text size.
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

Standalone targets may use an `.org`, `.md`, or `.markdown` extension and do
not need to be under the database root. Markdown uses CommonMark plus tables,
footnotes, strikethrough, and task lists; raw HTML is shown as text rather than
inserted into the page. Standalone files keep the table of contents and "Open
in Emacs" action, but omit backlinks, UUID and tag metadata, and note previews.
Opening a standalone file in Emacs always starts at line 1.

Local images and file links declared by a Markdown file are served through the
viewer. Relative targets resolve from the Markdown file's directory, while
absolute targets resolve as written. Undeclared files are not exposed.

Org files represented in the configured database graph retain the complete Org
note view, including backlinks. An Org file outside that graph is rendered as a
standalone file. For safety, an external file is exposed only when it is the
server's explicit startup target; changing the URL to another external path
does not expose that file.

## Local File and Attachment Links

For graph-backed Org notes, the viewer serves local `file:` and `attachment:`
targets only when the note declares the exact link:

- `file:` targets must resolve under the database root.
- `attachment:` targets must resolve under supported org-attach roots.
- Undeclared local files are not exposed by the server.

This keeps browser access scoped to the note being rendered and the links that
note actually contains.

## Architecture Notes

On a loopback bind, `pkms serve` loads an in-memory snapshot for the reader,
search, and graph. Its foreground monitor detects changes to discovered Org
files and publishes a new snapshot. The browser checks for revisions while
the graph is visible. It keeps existing node positions and briefly reheats
the layout so changes can settle in place. Reader
navigation preserves the loaded graph in the same document. The canvas backing
buffer and active physics worker are released while reading.

Non-loopback binds require an explicit start target and serve the existing
reader. The navigation workspace and editor launch are available on loopback.

CLI parsing and the editor callback live in the umbrella `pkms` crate. HTTP
routing, note rendering, static assets, previews, KaTeX, Syntect, and page
assets live in `pkms-web`.

## Related Docs

- [Command Reference](commands.md#navigation)
- [pkms-web crate](crates/pkms-web.md)
- [Architecture](architecture.md)
