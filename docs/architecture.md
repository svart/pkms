# Architecture

`pkms` is a local-first CLI for projects containing Org and Markdown documents. A normal invocation
resolves configuration, scans files, computes one result, prints to stdout, and
exits. The design favors predictable command-line behavior, parseable output,
and preserving user note data over background state.

## Runtime Shape

1. `pkms` parses CLI arguments with `clap`.
2. The command selects its scope. Single-database commands resolve the Org
   root from `--project`, then `PKMS_PROJECT_ROOT`, then the nearest directory with
   `.pkms.toml`, then the user config. Supported reads follow links declared
   in each project's configuration.
3. `pkms` resolves process environment inputs and passes typed parameters into
   domain crates.
4. Commands load only the data they need: configuration only, a graph, one
   `OrgSnapshot` containing parsed content plus graph indexes, task providers,
   an optional RAG index, or a foreground HTTP server.
5. Output is rendered as text, JSON, or NDJSON through shared output helpers.
6. The process exits, except for explicit foreground servers: `pkms serve` when
   built with `web` and `pkms rag serve` when built with `rag`.

Do not add implicit caches, daemons, or hidden persistent derived
state. The SQLite indexes built by `pkms rag index`
are explicit derived state. Source documents remain authoritative.

## Workspace Crates

| Crate | Role | Detailed docs |
|-------|------|---------------|
| `pkms` | Umbrella binary crate: CLI parser, config mapping, dispatch, output, and cross-domain orchestration. | [crates/pkms.md](crates/pkms.md) |
| `pkms-org` | Org discovery, parsing, immutable snapshots, graph indexes/traversal, link resolution, and raw typed org edits. | [crates/pkms-org.md](crates/pkms-org.md) |
| `pkms-md` | Markdown parser modes, heading metadata, source positions, and declared link and image destinations. | [crates/pkms-md.md](crates/pkms-md.md) |
| `pkms-db` | Note database command logic: health checks, validation, search, graph navigation, creation, extraction, and repair. | [crates/pkms-db.md](crates/pkms-db.md) |
| `pkms-task` | Local task semantics: state policy, org projection, canonical IDs, filters, show, and mutation use cases. | [crates/pkms-task.md](crates/pkms-task.md) |
| `pkms-rag` | Local retrieval services: indexing, encapsulated storage, embeddings, search, retrieval, and RAG HTTP API. | [crates/pkms-rag.md](crates/pkms-rag.md) |
| `pkms-web` | Local web viewer: note rendering, static assets, routes, previews, and foreground HTTP serving. | [crates/pkms-web.md](crates/pkms-web.md) |
| `pkms-web-layout` | Multilevel graph layout compiled to a WASM asset for the browser worker. | [Browser layout build](development.md#feature-specific-checks) |
| `pkms-tokens` | Leaf utility crate for token encoding, counting, and truncation. | [crates/pkms-tokens.md](crates/pkms-tokens.md) |

## Dependency Direction

The dependency direction is intentionally one-way:

- `pkms` may depend on all domain crates.
- `pkms-db`, `pkms-rag`, `pkms-task`, and `pkms-web` may depend on `pkms-org`.
- `pkms` and `pkms-rag` use the leaf `pkms-tokens` crate.
- `pkms-db` and `pkms-web` use `pkms-md` for Markdown parsing.
- `pkms-rag` and `pkms-web` use the mixed document inventory from `pkms-db`.
- Leaf crates have no dependencies on other PKMS crates.
- Domain crates must not depend on `pkms` or on each other unless the boundary
  check explicitly allows it.
- Domain crates should not read process environment variables; `pkms` should
  resolve environment-dependent values and pass them through typed config.

Run `scripts/check-crate-boundaries.sh` after changing crate manifests. The
check inspects each package's all-feature transitive dependency tree, so an
indirect path to a forbidden domain crate fails like a direct manifest edge.

## Command Flow

CLI wiring lives in the umbrella crate:

- `crates/pkms/src/cli.rs` and `crates/pkms/src/cli/task.rs` define arguments.
- `crates/pkms/src/runner.rs` dispatches parsed commands.
- `crates/pkms/src/command_context.rs` bundles shared resolved config and output
  access for command adapters.
- `crates/pkms/src/commands/` adapts CLI arguments to domain crates and renders
  output.

Reusable behavior belongs in domain crates:

- Org syntax, graph/snapshot loading, link resolution, and raw typed org edits
  go in `pkms-org`.
- Note database command behavior goes in `pkms-db`.
- Task source selection, filtering, IDs, and mutation planning go in
  `pkms-task`.
- Token encoding/counting goes in `pkms-tokens`; callers own token-budget
  policy.
- RAG indexing, embedding, storage, search, retrieval, and API behavior go in
  `pkms-rag`; callers use `RagIndex` rather than SQLite connections.
- Mixed document discovery and link resolution go in `pkms-db`. Web rendering
  and viewer routes go in `pkms-web`.

## Public Facades

Crate roots expose the stable cross-crate surface; implementation modules stay
private when callers do not need their types:

- The `pkms` library exposes only `run()`; parsing, config, dispatch, and output
  modules are binary implementation details.
- `pkms-org` exposes `Graph`, `OrgSnapshot`, focused loading inputs, parsed org
  models, and edit primitives while keeping graph construction, analytics, and
  traversal internals private.
- `pkms-task` exposes typed task use cases and read-only filter accessors rather
  than its parsed filter representation.
- `pkms-rag` exposes typed indexing/retrieval services and `RagIndex`; SQLite
  connections and queries remain private storage details.
- `pkms-web` exposes its viewer config/request/server facade from the crate root
  while routing and rendering modules remain private.

## Data Flows

### Note Database Commands

Commands such as `check`, `validate`, `resolve`, `query`, `get`, `stats`,
`orphans`, `path`, `suggest`, `new`, `extract`, and `fix` are reached through
`pkms` command adapters and use `pkms-db` plus focused `pkms-org` graph or
snapshot data.
See [Note Database Commands](note-database-commands.md).

### Mixed project catalog

The `pkms-db` document inventory supports Org and Markdown. Ordinary reads
such as `query` and `get --links` use the catalog. The `rag` feature indexes and
searches the selected root's mixed documents. Each project owns its settings
and index.
See [Project documentation](project.md).

### Linked Workspaces

`pkms` follows directional links from the home source and visits each
canonical root once. It loads a mixed catalog for lookup, link checks, and
graph analytics.
Source-qualified references preserve access to separate ID namespaces.
The viewer adapter supplies the catalog to `pkms-web` through `LinkedView`.
Workspace retrieval reads independent indexes and checks passages against
current source files before combining results.
See [Linked workspaces](configuration.md#linked-workspaces).

### Task Commands

`pkms task` command adapters live under `crates/pkms/src/commands/task/`.
They map CLI filters and modifiers into `pkms-task`, which collects task items,
preserves canonical local task IDs, and sends typed org edit requests to
`pkms-org` for local writes.
See [TODO and Agenda](todo-agenda.md) and [Task System Design](task-system.md).

### Web Viewer

`pkms serve` is compiled only with `--features web`. On loopback, its
foreground process monitors the selected project and its linked
sources and refreshes the in-memory reader and graph. The command adapter lives
in `pkms`, while document rendering, route handling, static assets, KaTeX,
Syntect, and preview behavior live in `pkms-web`. See [Web Viewer](web.md).

### RAG Retrieval

`pkms rag` is compiled only with `--features rag`. CLI and HTTP builds export the
mixed inventory from `pkms-db`, preserve native Org metadata, and write one
SQLite index per project. `pkms-rag` owns chunking, embeddings, SQLite storage,
BM25, dense and hybrid retrieval, and the foreground HTTP API. With `web`
enabled, the loopback RAG UI opens citations in the shared project viewer.
See [RAG Retrieval](rag.md).

## Output Contracts

User-facing commands should support `--output-format json` unless their command
contract explicitly documents a text-only exception, such as `pkms rag index`.
Stream-like commands should support `ndjson` when practical. NDJSON producers
emit one JSON object per line. Mixed document results carry a qualified `ref`
and include `uuid` when the target has an Org ID. Consumers read targets from
stdin via automatic pipe detection or `--from-stdin`.

See [JSON and NDJSON Output](json-output.md) and [Pipelining](pipelining.md).

## Feature Flags

| Feature | Default | Purpose |
|---------|---------|---------|
| `web` | off | Enables the foreground viewer. |
| `ssh` | off | Enables remote SSH `file:` link checks in `pkms-db`. |
| `rag` | off | Enables mixed project indexing, retrieval, and the RAG HTTP API. |

`pkms-rag` has a crate-level default `fastembed` feature. The umbrella `pkms`
crate enables `pkms-rag` only through the `rag` feature; RAG builds use
FastEmbed unless the dependency configuration changes. The FastEmbed dependency
is configured with rustls for Hugging Face model downloads and ONNX Runtime
binary downloads.
