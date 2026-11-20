# PKMS browser navigation plan

Turn `pkms serve` into a local browser workspace for finding, reading, and exploring notes. A reader can open the launcher, find a passage by text or tag, jump to its section, and explore its links without leaving the browser. The interface should feel fast on every keystroke, keep the note prominent, and make richer context easy to reveal.

This is a proposed design and implementation sequence. It assumes a read-only browser, a foreground server, local assets, and Org files as the authority. Emacs integration consists of one explicit **Open in Emacs** button.

## Research and design decisions

| Precedent | Adopt for PKMS |
| --- | --- |
| [VS Code Quick Open and command palette](https://code.visualstudio.com/docs/editing/getting-started/editor-tutorial) | One keyboard entry point, short mode prefixes, and immediate selection. |
| [JetBrains Search Everywhere](https://www.jetbrains.com/help/idea/searching-everywhere.html) and [Recent Locations](https://www.jetbrains.com/help/idea/recent-files-and-changes.html) | Mixed results and visible scopes, recent destinations on an empty query, and enough context to distinguish duplicate names. |
| [Emacs incremental search](https://www.gnu.org/software/emacs/tour/) and [Consult](https://github.com/minad/consult) | Update as the user types, highlight matching text, preview without committing navigation, and restore the original location on cancel. |
| QShell launcher, local `services/Launcher.qml`, `modules/LauncherCard.qml`, and `lib/launcher.js` | Preserve the query across scopes, focus the input on open, support fast arrow navigation, and rank word boundaries and initials. |
| [SiYuan](https://github.com/siyuan-note/siyuan/blob/master/README.md) | Use section-level destinations, an outline, and backlinks that lead to useful context. SiYuan is the working interpretation of “siyan.” |
| [Org-roam UI](https://github.com/org-roam/org-roam-ui/blob/main/README.md) | Make the current note's neighborhood a first-class view, with a broader overview, tag filters, and an explicit way back to the current note. Browser navigation drives focus. |

## Reading and navigation

- Keep a small header with the current title, a visible **Search** button, a **Graph** button, and the Emacs logo where opening a file is available. Use the existing bundled typography and light/dark preference as the starting point. Use a comfortable prose measure, clear heading hierarchy, and a quiet accent shared by search highlights, focus rings, and graph selection. Preserve wide tables and code through local overflow.
- Keep outline, tags, links, and backlinks accessible in one contextual panel. Show the outline alongside the article on wide screens and use a drawer on narrow screens. A tag opens the launcher with the corresponding filter. Keep backlink destinations and heading context visible on demand. Preserve existing note formatting, attachments, link previews, and browser zoom.
- Use a single destination model for links, outline entries, search results, recents, previews, and graph selections. Normal links support opening a new tab, copy-link, reload, and browser Back/Forward. Committing navigation adds a history entry. Preview and graph hover leave reading position and history alone. Restore scroll and focus when returning from a graph drill-down or canceling the launcher.
- Add an **In this note** scope for jumping to headings and matching passages in long notes. Reuse the launcher and its highlights. Keep native browser Find available for searching the exact rendered text.
- Make targetless `pkms serve` open the workspace with search, recent notes, and a way into the graph. Preserve explicit UUID, title, and file starts, `--open`, and existing startup event fields for those invocations. Define the targetless JSON event with integration tests. A detached startup Org or Markdown file keeps its own reading behavior and can reach database search when a database is available. Its graph action opens the overview.

## Launcher and search

Use **Ctrl+Shift+Space** as the launcher shortcut. Leave **Ctrl+P** available for browser Print. Verify the new shortcut in real Firefox and Chromium with the page focused, including input and IME behavior and desktop keybinding conflicts. The Search button is always available. Give the input focus immediately. Arrow keys move the selection, Enter commits, and Escape closes and restores focus. Keep optional preview beside the results on wide screens and inline on narrow screens. Use a native modal dialog with an accessible result-list pattern and announce loading or empty results without reading every row aloud. [Chrome shortcuts](https://support.google.com/chrome/answer/157179), [Firefox shortcuts](https://support.mozilla.org/en-US/kb/keyboard-shortcuts-perform-firefox-tasks-quickly), [W3C combobox pattern](https://www.w3.org/WAI/ARIA/apg/patterns/combobox/), [W3C modal dialog pattern](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/).

| Input or mode | Behavior |
| --- | --- |
| Empty | Session recents and relevant actions such as Focus graph, Outline, Backlinks, and Refresh notes. |
| `routing` | All searches note titles and aliases, headings, tag names, and body passages in one list. A tag suggestion applies that filter. |
| `#network routing` | Exact tag filter plus free text. Multiple tags combine with AND. Offer completion for a partially typed tag, including tags already used in headings. |
| `title:routing`, `heading:routing`, `text:routing` | Restrict text matching to the selected field. Visible All, Notes, Headings, Text, and Tags scopes provide the same narrowing without syntax. Keep the query when switching scopes. |
| `text:"routing table"` | Match a phrase within one passage. Support quoted terms and escaped delimiters, including a literal leading `#` or `>`. Recognize only the documented field prefixes so values such as `https://` remain searchable. |
| `> focus graph` | Filter a fixed list of browser actions by label or alias. Dispatch an action ID through a known handler. |

Match plain terms conjunctively within a destination's searchable fields. Title and alias ranking starts with exact, prefix, and word-boundary matches, then initials, substring, and fuzzy matches. Heading results show the parent note and breadcrumb. Index searchable body text by section and bounded passages, including pre-heading text and readable code blocks. Rank exact phrases and token matches above bounded one-edit typo and transposition matches. Preserve Unicode and searchable punctuation such as `C++`, and use fixtures for scripts that need tokenization beyond whitespace. Define effective tags using file tags and the existing heading inheritance rules, so a tagged section does not make unrelated sections eligible.

Each row shows a destination, the minimum disambiguating breadcrumb, and one highlighted snippet where relevant. Keep output deterministic with stable identity as a final tie-breaker. Reserve room for body-only results in All, cap repeated matches per note, and make further results available through a scoped or expanded list. Preserve selection by destination while results update. Cancel superseded browser requests and ignore late responses. Render snippets as text plus validated highlight ranges. Jump to the matched passage where the renderer has a reliable anchor and otherwise to its enclosing heading or note.

Search covers readable Org files in the configured discovery scope, including files without an Org ID. Give those files server-resolved opaque handles derived from the scoped inventory. Files ignored by the scan, undeclared assets, and unrelated external files are outside that inventory. Search and in-note outline include headings without IDs. Graph identity remains based on the existing Org IDs.

## 2D graph

**Focus graph** opens a fullscreen canvas with the current note and its
neighbors highlighted. Every eligible node is available in the full graph.
A single click highlights and fits a neighborhood, with the surrounding
graph dimmed. A double-click opens the note. A left-arrow control returns to
the previous reader. Settings control whether subnotes and dailies are
visible, and the browser stores the settings and theme.

The browser keeps the data and node coordinates in one graph instance across
in-tab navigation. It releases the canvas backing buffer and worker while
reading. On return, it fits the requested note's neighborhood or the full
graph. A foreground monitor detects changes to discovered Org files. The
visible graph checks generation changes and reuses known coordinates.

Use d3-force-3d in 2D in a dedicated worker. The canvas uses degree-based
node colors and plain links. The default scope includes subnotes and excludes
files under daily directories. Keyboard graph selection, the launcher, and
settings remain accessible without visible navigation panels.

## Code and data boundaries

- Keep rendering and browser APIs in `pkms-web`, CLI wiring and the editor callback in `pkms`, and reuse parsed data from `pkms-org`. The shared `NoteViewer` is also adapted by `pkms rag serve`. Enable the workspace shell and endpoints for standalone `serve` and exercise the embedded reader's existing routes in the combined-feature gate.
- Build graph, search projection, and graph-backed reader/preview content from one in-memory `OrgSnapshot` generation. Reuse its source buffers where possible. The current viewer loads graph metadata at startup and rereads note text per request, which can invalidate line anchors. Build a replacement after discovered Org files change or on an explicit **Refresh notes** action, and publish it once the build succeeds. Continue serving the last successful generation on failure. Switch browser state to the new generation together and clear stale requests. Use the same snapshot for graph-backed asset declaration checks and revalidate allowed roots against the live filesystem when serving bytes.
- Prefer stable note and heading IDs in generated reader links. Currently `/?id=<heading-id>` resolves to the owning note without a fragment, and internal heading links use `#h-<line>`. Resolve a heading ID to the current rendered anchor and keep old links functional. Encode generation information when linking to line-based destinations without an ID. If the generation has changed, re-resolve a unique local heading or passage fingerprint if available and otherwise open the note with a brief location-changed message. Preserve incoming link previews and avoid duplicate browser history entries on canonicalization.
- Start with a bounded server-side metadata matcher and normalized section/passage scan over the existing parsed data. Compare it against a server-side RAM index if it misses the latency or quality gates. [Tantivy's fuzzy term query](https://docs.rs/tantivy/latest/tantivy/query/struct.FuzzyTermQuery.html) is a candidate for one-edit term matching. Compare query quality, startup cost, binary size, and peak memory on the same corpus. Keep full text on the server and return only bounded matches and requested previews. Persist no derived data.
- Propose internal GET routes for search, global graph, and neighborhood, and an explicit POST for refresh. Return generation, typed destinations, minimal metadata, and truncation information. Validate query size, result limits, hop depth, and target identity server-side. Avoid absolute path exposure in the new APIs. Measure competing search, preview, note, and graph requests because the TCP accept loop currently serves serially. Add request read limits and timeouts and introduce bounded concurrency if serial handling misses the gates. Refresh must leave normal reads responsive.
- Use a recognizable Emacs SVG on the button, with the exact tooltip and accessible name **Open in Emacs**. Verify file-specific licensing and include the applicable notice. Use the existing callback with a server-resolved target and source line. Check the live file before passing a section line to the editor and re-resolve stable heading IDs after edits. Propagate child launch failures to the web UI while preserving task-open behavior. Keep standalone-file line 1 behavior. Validate the allowed Host and same-origin intent for editor and refresh POSTs, and disable editor launching on non-loopback binds. Confirm search and graph route exposure under existing bind settings explicitly, since they make bulk navigation available. Preserve declared-file allowlists and accept only server-resolved destinations for the editor action. [Upstream icon](https://github.com/emacs-mirror/emacs/blob/master/etc/images/icons/hicolor/scalable/apps/emacs.svg), [GNU Emacs options](https://www.gnu.org/software/emacs/manual/html_node/emacs/emacsclient-Options.html), [Fetch Metadata](https://www.w3.org/TR/fetch-metadata/).

## Performance and acceptance

These are proposed implementation gates. Establish baselines in the first slice and record hardware, browser, corpus size in bytes, passages, nodes, edges, build mode, and cold/warm conditions with every comparison. Generate reproducible 1k-, 10k-, and 50k-note corpora with sparse clusters, heading nodes, common terms, and high-degree hubs. Use the 10k corpus as the initial release target and the 50k corpus to test visible limits and responsiveness.

| Path | Proposed release target on local reference hardware |
| --- | --- |
| Startup and refresh | Explicit-target cold first readable paint within 15% of the current release build on the same corpus. Search ready within 2 s of reader availability at 10k notes. Old generation remains usable during refresh. Record peak RSS, including old and replacement generations. |
| Launcher | Warm keydown to input paint p95 ≤ 50 ms. Final keystroke to visible warm results p95 ≤ 150 ms, including debounce, and body-only results meet the same target under ordinary concurrent reading. |
| Reader | Warm navigation or Back to usable reader p95 ≤ 200 ms for ordinary notes, with the same position where applicable. Graph bundle and graph data stay off the initial reader load. |
| Graph | Warm one-hop open to usable graph and neighbor list p95 ≤ 300 ms. Pan and zoom target 60 fps with p95 frame times ≤ 20 ms on representative views, including a dense neighborhood. Global overview controls are usable within 1 s at 10k, and searchable drill-down remains available at 50k. Idle layout consumes no continuous animation work after settling. |
| Graph to reader and back | Reuse the same coordinates and filters on an unchanged generation and fit the selection or full graph. Target p95 ≤ 300 ms for returning to a warm neighborhood. Across 20 graph-to-reader round trips, check that reading retains only bounded graph state and loaded code, that canvas and worker resources are released, and that retained heap and buffer use do not grow with each visit. |
| Quality | A judged fixture set must rank exact note names first, put expected fuzzy title/heading/body destinations in the top five for at least 90% of labeled cases, and pass all tag and phrase correctness cases. Include duplicate headings, ID-less notes, mixed scripts, code, and late updates. |

Check the whole path from launcher to passage to neighborhood and back to reading. Exercise keyboard-only operation and a screen reader, focus restoration, live status, light/dark contrast, reduced motion, touch, 200% zoom, and browser Back/Forward. Review real-browser captures of reader, palette, dense graph, and narrow layout for label overlap, visual hierarchy, and readable snippets. Run mocked editor tests and smoke-check the logo on pointer hover and keyboard focus. Keep source fixtures synthetic and benchmark without requiring access to a private database.

## Implementation sequence

| Slice | Depends on | Acceptance and verification |
| --- | --- | --- |
| 1. Baseline and interaction prototype | — | Use an embedded fixture and browser prototype to measure current startup/read time, verify Ctrl+Shift+Space and native Print in Firefox and Chromium, and compare a dense Canvas neighborhood with a saved-and-restored view. Record measurements and choose the initial matcher and graph renderer. |
| 2. Canonical reading destinations | 1 | Establish the initial shared snapshot and reader destination contract. Direct heading UUID, legacy line anchor, and ID-less section resolve to the expected text. Verify Back, reload, and reader/preview integration with duplicate headings, no-ID notes, standalone files, and existing attachment rules. |
| 3. Workspace entry and metadata launcher | 2 | Launch with or without a target, search titles/aliases/headings/tags, switch scopes, and execute a small set of browser commands. Verify keyboard, IME, empty recents, and stable selection using Rust fixtures and real browsers. |
| 4. Full-text results | 3 | Exact, typo-tolerant, filtered, and phrase searches return actionable snippets in All and In this note. Verify relevance and latency gates, stale-response handling, and safe rendering using shared fixture queries and browser runs. |
| 5. Coherent refresh | 4 | Edit, rename, and remove fixtures while serving. Verify old requests remain consistent, refresh publishes a complete generation once, failure retains the old generation, and an outdated line anchor has a safe fallback. Verify explicit refresh and overlapping requests by integration test. |
| 6. Emacs action | 2 | Ship the logo, tooltip, accessible name, and local POST. Verify target and line with a recording opener and verify denied requests have no editor side effect. Exercise combined `web,rag` reader compatibility. |
| 7. Neighborhood graph | 2, 5 | Open the current note's directed neighborhood and double-click a node to read it. Verify browser Back restores the existing canvas and full or focused scope. Check heading identity, edge provenance, complete graph counts, reduced motion, and repeated resource release with graph fixtures and browser traces. |
| 8. Global graph and reading polish | 3, 6, 7 | Switch between overview and neighborhood, search for a node, filter, focus, and return to the reader. Run scale and visual checks, close remaining keyboard and responsive issues, and document workspace startup, search syntax, refresh, and graph controls. |

Checkpoints after slices 2, 5, and 8 respectively cover stable destinations and baseline evidence, usable browser search with coherent updates, and the complete reading/graph workflow. The Emacs button can proceed alongside search once the destination contract is stable. At release run the [web-specific checks](../docs/development.md#feature-specific-checks), the [fast pre-commit gate](../docs/development.md#fast-pre-commit-gate), and the browser acceptance checks above.

## Decisions to verify before implementation

- Decide search and graph availability for existing non-loopback binds after checking actual `--host` usage. The plan assumes a local workspace and host-editor actions on loopback only.
- Validate the provisional performance envelopes and launcher shortcut against the reference browser matrix. Tune the prototype using measured search, graph restoration, and retained-memory traces.
- Confirm whether “siyan” refers to SiYuan and identify any particular workflow worth carrying into the reading prototype.
