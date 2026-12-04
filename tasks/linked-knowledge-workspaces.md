# Linked knowledge workspaces for PKMS

Status — implemented and verified

Recursive workspace configuration and initial CLI search and navigation are
available, together with a mixed foreground viewer. Integration fixtures cover
cycle traversal, directional scope,
mixed Org and Markdown results, source-local ID resolution, Org file links
and backlinks, document paths, and passage coordinates passed to an editor
through NDJSON. The project adapter currently uses the existing `web`
feature. Markdown-origin edges and project overlays use the shared link model.
The HTTP fixture verifies cross-source reading, PDF pages, evidence scope and
live refresh. Federated RAG reads independent indexes and checks each passage
against the current source before ranking. Tests cover a shared token budget,
missing-index fallback, stale and excluded documents, and a PDF page citation.
The launcher and graph have source selectors tested in Chromium. CLI
`resolve` searches titles across the view and resolves bare IDs in the home
source. Validation and checks report source-qualified link problems. Graph
statistics, hubs, orphans and suggestions use the active workspace.
Workspace output guidance and a JSON schema are available. Heading-owned
Org attachments and their PDF page fragments work in the linked viewer.
Search match limits, section extraction, tags and mentions use the workspace
catalog. The graph presents one node for each canonical file.

A read-only pilot used the personal and PhD indexes and a curated Breeze
source without an index. Three queries exercised indexed and live lexical
results. Every returned reference reopened the matching source file. The
Breeze-only workspace exposed only Breeze.

The acceptance run used a temporary configuration and the checkout binary.
Personal search reached the PhD manuscript's citation map, the PhD view
resolved a personal research note, and the Breeze-only view found and reopened
the Controller workflow specification. First and repeat process timings were
0.048 and 0.050 seconds for curated Breeze docs, 0.361 and 0.361 seconds for
the broad all-scenario scan, and 3.137 and 3.176 seconds for the three-source
view. OS cache state was uncontrolled. The mixed viewer fixture picked up a
source edit in about 1.05 seconds.

Verification covered the repository formatting and crate-boundary checks,
Clippy with default and all features, the default CLI integration suite, the
all-features test suite and build, the web-only and RAG-only configurations,
the Chromium workspace suite, and schema validation of live JSON output.

## What this should enable

From the personal PKMS, find a research concept, open the relevant PhD
manuscript passage, and follow its citation to a source. From the PhD project,
find the personal notes selected for research and the Breeze implementation
docs that provide evidence. From an application repository, let an agent look
up Breeze architecture, contracts, and ADRs with paths it can open and cite.
Each workspace chooses what it can read.

The source files and their owners stay in place. The main use case is to
find and cite authoritative material across sources. Writing notes and managing
tasks continue through the owning database or project.

## Evidence from the current setup

| Source | Current behavior | Implication |
| --- | --- | --- |
| Personal Org PKMS | An Org database with note and heading IDs, attachments, task conventions, and its own retrieval index. The *Breeze workflow engine* note already has file links to the Controller specification and implementation docs. *Dissertation research directions in distributed networking* provides a separate concept entry point. | Keep UUIDs and the current Org link syntax. Make existing declared links into selected project documents navigable when those documents are in view. |
| PhD | `pkms project` already searches and retrieves Org and Markdown. The project config selects a project-local BM25 index. The manuscript's citation map has its own generated relations and line and PDF page references. | Keep using the project scanner, citation overlay, and index settings. Federated hits should open at the same evidence as project-local hits. |
| all-scenario | DevHelpers' workspace guide links to sibling repositories that own the contracts and ADRs. A live project search found DevHelpers docs. The checkout also contains feature worktrees and assorted experiment material. | Begin with an explicit set of canonical docs. Keep a common project root for sibling relative links. Make feature branches a separate source selection when that workflow is needed. |

Today the Org graph and filters assume one root. The project scanner scopes
paths, IDs, and assets to a separate root, and the web viewer selects Org or
project mode when it starts. Both RAG paths use the same storage crate with
independently configured indexes. A project RAG identifier hashes its relative
path, so two projects can have the same identifier for `README.md`. These are
the main points where a source identity needs to be carried explicitly.

See [architecture](../docs/architecture.md),
[project navigation](../docs/project.md),
[Org scope filters](../crates/pkms-org/src/scope.rs),
[project link resolution](../crates/pkms-web/src/serve/project.rs),
[web generation and refresh](../crates/pkms-web/src/lib.rs), and
[project RAG records](../crates/pkms-rag/src/project.rs).

## Recommended model

A **source** is a named filesystem root with one discovery policy. Start with
two source types: an Org database and a documentation project. An Org source
keeps its Org IDs, ignore rules, and attachment conventions. A project source
keeps its file and section links, ignore rules, and optional relation overlay.
Allow a project source to limit discovery to specific paths. PDFs and images
remain linked assets, and indexed text continues to come from document sources.

A **workspace** is a named view with a home source and a list of workspace
imports. Follow outgoing imports recursively. If Personal imports PhD and
PhD imports Breeze, Personal sees Breeze. A project that imports Breeze
gets Breeze and its own outgoing imports. A shared import by itself creates
no connection between the workspaces that use it.

Loops are valid. Mark workspaces visited by their configured key before
following imports. Each reachable workspace contributes once, including in
a diamond or a cycle. Deduplicate overlapping inventories by canonical file
identity. Workspaces in a cycle can reach each other's home sources and all
imports reachable from that cycle. To make only a small research collection
available downstream, make that collection a workspace with a limited home
source and its own import list.

Backlinks are computed from the current view. Opening an imported document
stays in that view. It uses the document's owning source to interpret local
links and attachments.

| Workspace | Home | Direct imports |
| --- | --- | --- |
| Personal research | Personal Org | PhD |
| PhD on this machine | PhD | Selected personal research notes, Breeze docs |
| Breeze docs | Canonical all-scenario documentation | Empty in the pilot |
| An application or agent workspace | That project | Breeze docs |
| Shared PhD checkout | PhD | Locally mapped workspaces explicitly selected for that checkout |

Use the full personal database for the private PhD workspace if desired.
Before sharing workspace definitions or serving them outside the local
machine, decide what personal research is intentionally in scope. A curated
collection can start as a path selection in the local registry. It needs no
move of files that already live in a suitable subtree. Workspace selection
governs PKMS results and navigation. Operating-system permissions govern
filesystem access.

For version one, keep the source registry and workspace membership in
machine-local user configuration. A project's existing `.pkms.toml` can
continue to supply local project settings. Portable declarations of logical
source names can follow after the pilot if other machines need the same
workspace. The user's local registry should resolve their paths and imports.
Use explicit workspace selection first. After the pilot, a local per-project
default may be useful for agents that repeatedly issue the same commands.

For example, `home` names a source in the local registry and `imports` names
other workspaces. The keys are illustrative.

```toml
[workspaces.personal]
home = "personal"
imports = ["phd"]

[workspaces.phd]
home = "phd"
imports = ["research-notes", "breeze"]

[workspaces.research-notes]
home = "research-notes"

[workspaces.breeze]
home = "breeze"

[workspaces.controller]
home = "controller"
imports = ["breeze"]
```

In this example, `controller` can be a checkout or worktree. If its files also
appear in `breeze`, use one owning occurrence of the same physical file in
that workspace. Different checkouts are distinct, even if they have the same
relative paths. Pick the intended checkout for normal agent queries and add
both explicitly when comparison is the goal.

### Why this model

| Approach | Fit |
| --- | --- |
| Symlink all roots into one tree | Quick filesystem shortcut. It gives the scanner one apparent hierarchy and leaves source identity, attachment roots, overlapping checkouts, and directional visibility unresolved. |
| Run each source separately and merge output | Already useful for a search experiment and a good fit for independent RAG indexes. A shell wrapper leaves cross-source links, backlinks, and browser navigation up to the caller. |
| Flat list of sources per workspace | Easy to read for one workspace. Every consumer must repeat the same dependency list and stay in sync as it changes. |
| Directed recursive imports with source-aware destinations | Lets related workspaces reuse dependencies. Adding an outgoing import changes the visibility of downstream consumers, so `info` needs to explain how each source became reachable. |

## Command and link behavior

Example commands for configured workspace names:

```sh
pkms --workspace personal info
pkms --workspace personal query "workflow acceptance"
pkms --workspace personal get 'breeze:DistributedController/docs/specification/scenario-spec.md'
pkms --workspace phd query "inference" --source breeze
pkms --workspace phd serve --open
pkms --workspace phd rag retrieve "evidence for the inference budget"
```

- **Scope.** `info` reports the home source, direct imports, effective
  paths and filters, and how each reachable source was included. Report a
  deterministic discovery chain per source and surface missing imports.
  Showing a cycle should be informational. A source filter
  narrows search hits and preserves the workspace's link visibility.
  Existing standalone invocations use their current selection rules.
  Reject ambiguous combinations of `--workspace` with `--db` or `--path`.
- **Destination identity.** Carry a source key with a document or Org
  node identity and an optional section or passage location. A bare Org UUID
  in a workspace CLI command resolves in its home source. Use a qualified
  reference for an imported UUID. Duplicate IDs within an owning database
  are ambiguous. Equal IDs in independent databases are valid and have
  distinct qualified references. Text search can return both.
  Use the canonical file location to detect overlapping registrations such
  as a symlink alias or a curated subset plus its parent. Scanning the
  same file once differs from reporting two distinct files with the same ID.
- **Pipelines.** Workspace output includes a round-trippable `ref`, source,
  path, and available position. Retain the current `uuid` field where it has
  its current meaning. Workspace consumers use `ref` when present and
  accept legacy `uuid` records in the home source. A piped reference goes through the same
  scope checks as a typed reference. Fixing a duplicate remains an explicit
  operation on its owner.
- **Content links.** Resolve standard Org `id:` links in the declaring
  document's owning source, including heading IDs. Scope the resolved
  destination to the active view. A curated selection retains the identity
  of its owning database and exposes only its selected files. Importing
  another database never changes where an existing bare ID link points.
  Resolve relative file links from the declaring file with its format's
  existing section rules. Recognize declared file links and section anchors
  into reachable sources. Use those edges for cross-source backlinks. Keep
  overlay citation and bibliography edges with their evidence. An absent
  target is unresolved in this workspace. A diagnostic can distinguish
  exclusions it already knows about without scanning other sources.
  Workspace link checks resolve targets against the active view and report
  their results with the originating source. Standalone checks still reflect
  the standalone source's scope.
  Use file links for the first cross-source authoring workflow. If files
  move often enough that link stability matters, add a separate qualified
  link that explicitly names the destination source and its Org ID. Keep
  the standard `id:` syntax source-local.
- **Commands with broader meaning.** Extend `query`, `resolve`, `get`,
  and `open` first. Then add graph traversal and suggestions, targeted link
  checks, and source-aware statistics. Document what filters mean per source.
  Apply graph metrics to the selected view and label them accordingly.
  Keep note creation, extraction, repair, and task IDs scoped to the owning
  database. Early workspace support can give an explicit error for commands
  whose cross-source behavior is still undefined.
- **Source health.** Report missing roots explicitly in `info`. For the
  first implementation, fail a CLI command that requires a missing source
  and identify it. Later search can support partial results with an explicit
  completeness indicator. Diagnostics must preserve parseable stdout.

## Browser and retrieval

Use the same resolved workspace and references in the CLI and web viewer.
Search and reader results show source and section. Add a source filter to
the existing launcher and graph UI. Start with cross-source reader links,
previews, and backlinks. Preserve PDF page fragments, citation evidence, and
the source's attachment rules. Serve only declared assets allowed by the
owning source's policy. Resolve document and asset requests through the
workspace inventory and check canonical paths before reading file contents.
The foreground viewer watches the selected inventories and publishes one
consistent generation of reader, search, and graph data. A failed refresh
reports the source and can retain the previous generation for content edits.
Changing workspace membership should create a new generation or require a
restart in the first version.

Keep one derived retrieval index per source corpus on disk. A workspace
queries only the indexes for its selected sources. Verify that an index
belongs to the resolved root and corpus definition before using it. A narrower
effective corpus needs either an engine-level scope filter before ranking or
its own index. Reuse compatible indexes first. Apply the configured query
mode and embedding settings for each source and combine ranked candidates
as an initial baseline. Raw BM25 scores from independent indexes and dense
scores from different embedding models have different scales. Test rank
fusion against a small set of real queries and apply a single final result
limit and token budget. Retain source, document, passage, and PDF page
coordinates. Use the shared live graph for navigation. Cross-source
retrieval expansion can follow once ranking and link resolution are measured.

Show index availability, mode, and last indexed time per source. Keep a
source-specific status check for exact drift and refresh affected indexes
explicitly. A missing index should produce an actionable diagnostic and,
once enabled, a clearly labeled lexical fallback using the source's live
search. Measure mixed ranking before considering a shared index or a more
complex reranker.

## Implementation sequence

| Slice | Depends on | Acceptance and verification |
| --- | --- | --- |
| 1. Workspace inventory | — | Two Org sources and one project can be selected explicitly. `info` exposes direct and effective imports. Test a one-way chain, shared import with no reverse edge, self-loop, mutual cycle with an outgoing import, and diamond with one inventory per source. Also verify unavailable roots and existing root precedence. |
| 2. Live lookup and open | 1 | Mixed `query` returns source and position. Its NDJSON round-trips through `get`, and `open` uses that exact file and line. Test colliding titles and paths, IDs reused by independent sources, duplicate IDs within one source, bare versus qualified lookup, and out-of-scope references. |
| 3. Cross-source navigation and checks | 2 | Personal → Controller spec and PhD → selected Org heading resolve using declared file links. An imported note's bare Org IDs resolve in its owning source even when the home source contains the same ID. Test backlinks, unavailable and excluded targets, section links, and the existing link and pipeline contracts. |
| 4. Mixed web viewer | 3 | Open a mixed workspace, search by source, follow links and backlinks, and open PhD citation evidence and a PDF page. Run browser checks plus fixtures for colliding filenames, excluded assets, and a source edit while serving. |
| 5. Mixed retrieval | 2, using 3 for live graph navigation | Query separate Org and project indexes, open every returned result by its reference, and check one overall budget, freshness reporting, and missing-index behavior. Use an offline fixture and a small judged query list for the three real sources. |
| 6. Extend remaining read commands and publish guidance | 3–5 | Extend supported analytics and suggestions with documented scope. Update command docs, structured schemas, and the agent skill. Verify standalone project and Org workflows alongside the mixed workspace. |

Use existing Org and project scanners and compose their results into a source-aware
read model. Keep config and policy resolution in `pkms`. Put parsers and
format-specific resolution with their existing owners. Mixed headless commands
should eventually use the project inventory and resolver without HTTP or HTML
dependencies. Extract only that shared model if the first vertical slice
requires it, and keep the existing crate dependency direction. Normal commands
continue to read from the filesystem for each invocation.

Review after slice 2 with the personal/PhD pair and after slice 4 with the real
three-source workflow. Record cold and warm scan times and browser refresh time.
Measure selected canonical docs and a broad all-scenario scan to decide where
filtering or lazy loading is needed. Verify existing default, web, and RAG
feature combinations and run the [repository gate](../docs/development.md#fast-pre-commit-gate).

## Choices for the pilot

1. Select the personal notes PhD should see. Use the full database in a
   private workspace or select a smaller research collection for regular agent
   use.
2. Select the first Breeze corpus. Start with DevHelpers' workspace guide and
   docs, Breeze docs, and Controller docs. Include the documentation targets
   those guides need, then grow by repository as actual queries demand it.
3. Judge integration by three journeys: a PhD citation from personal search, an
   Org research note from PhD, and an agent finding and opening the governing
   Breeze contract using a project workspace that has no personal scope.

Defer replication, remote sources, cross-source writes, a combined task
numbering scheme, and an editor-specific link format. These capabilities are
independent of the three pilot journeys.
