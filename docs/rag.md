# RAG Retrieval

## Retrieve across linked workspaces

```bash
pkms rag status --output-format json
pkms --workspace phd rag retrieve "evidence for the inference budget" --mode bm25
pkms rag retrieve "workflow acceptance" --output-format ndjson |
  pkms get --from-stdin
```

Each source uses its own index. The personal Org database defaults to
`.data/pkms-rag.sqlite3` below `db_root` and can override it with
`[rag].rag_db`. Projects default to `.data/pkms-rag.sqlite3` below
their own root and can set `[rag].index_dir` in their own `.pkms.toml`.
In the source registry, `[sources.NAME].rag_db` can also select an index
path. Relative index paths start at the source root.

The workspace checks indexed paths and content against the current visible
files before ranking passages. Changed and missing notes are reported by
source. If an index is missing, keyword and hybrid queries use labeled live
lexical results for that source. Dense queries require a compatible index.
Refresh each index with `pkms rag index` or `pkms project index` against its
owning source.

Results from independent indexes are interleaved by local rank. A workspace
applies one result limit and one passage token budget. JSON includes
per-source index health. NDJSON emits just the passage records with
source-qualified references and line positions. See
[linked workspace configuration](configuration.md#linked-workspaces).

`pkms rag` is available in builds made with `--features rag`. It provides local
retrieval over an org-roam notes database, builds a SQLite index from current
notes, can ingest retrieval NDJSON directly, stores sparse and dense retrieval
data locally, and exposes the same data through CLI commands, structured output
where supported, and a foreground local HTTP server.

For implementation boundaries, see the [pkms-rag crate docs](crates/pkms-rag.md).


For a directory of project documents, use [project retrieval](project.md#build-and-search-the-retrieval-index).

## Quick Start

Install or run with the feature enabled:

```bash
cargo install --path crates/pkms --features rag
cargo run --features rag -- --project ~/Documents/org rag status
```

Use the configured `pkms` database root:

```bash
pkms init-config --project ~/Documents/org
pkms rag index
pkms rag status
pkms rag retrieve "agenda inspect tasks" --limit 5 --mode hybrid
```

`rag status` compares the current Org and Markdown documents with the selected SQLite index.
Its `source` object reports discovered files, unique indexable note IDs, IDs
present in both source and index, indexable notes with no retrievable chunks,
files excluded because their note IDs are duplicated, source notes missing
from the index, indexed notes whose file content changed since indexing
(`changed_notes`), and indexed notes no longer present in source. Configured
ignore patterns define the source scan and are not counted as excluded files.
The index never refreshes itself: non-zero `missing_notes` or `changed_notes`
means the project index needs a rebuild. CLI and HTTP search and retrieval
omit changed, missing, and removed documents until the next rebuild. A
missing index reports `index_exists: false` in JSON. Read commands leave the
index path untouched. The top-level `stale_chunks` counter is internal ingest
bookkeeping and is normally zero; it does not measure index freshness.
Text output shows the last successful full rebuild as a UTC date and time, or
`never` if an index has yet to complete one. In JSON, `last_indexed_at` is a
Unix timestamp in seconds or `null`. Incremental `rag ingest` leaves this
timestamp unchanged.

Project indexes record their owning root. Indexing and querying from a
different root rejects that path, including during a forced rebuild. Choose
a separate index path for direct NDJSON ingestion.

Override the index path while using the configured `pkms` database root:

```bash
pkms rag index --rag-db .data/pkms-rag.sqlite3
pkms rag search "externalHostname" --limit 10 --rag-db .data/pkms-rag.sqlite3
```

FastEmbed is the default embedding provider. It may download model files on
first use. For deterministic local tests or environments where model downloads
are not desired, use the hash provider consistently for both indexing and
retrieval:

```bash
export PKMS_RAG_EMBEDDING_PROVIDER=hash
pkms rag index --rag-db /tmp/pkms-rag.sqlite3
pkms rag retrieve "agenda inspect tasks" --rag-db /tmp/pkms-rag.sqlite3
```

Serve the local browser UI and HTTP API:

```bash
pkms rag serve --host 127.0.0.1 --port 7337
```

Then open the printed URL. The process stays in the foreground. The `pkms` CLI
uses the resolved `db_root` as the default serve source, or uses `--notes-root`
or `--index-source` when one is passed, so `pkms rag serve` starts a background
rebuild on launch. Use `GET /index/status` or the UI to watch progress. In
builds with the `web` feature, result titles open the rendered note viewer using
the same routes as `pkms serve`; without that feature, result titles remain
plain text.

## Architecture

The RAG implementation lives in the `pkms-rag` crate and is wired into the
umbrella `pkms` binary through the `rag` command namespace.

The current data flow is:

1. `pkms rag index` loads Org and Markdown documents from the resolved project root.
2. Org notes are exported through `pkms-org` parsing, including note metadata,
   headings, tags, links, aliases, and source locations.
3. Exported notes are chunked and written as retrieval records.
4. The indexer ingests records into SQLite tables for notes, chunks, links,
   SQLite FTS rows, and embeddings.
5. Search and retrieval read the SQLite index and return cited chunks with note
   titles, paths, heading paths, source line ranges, scores, and text snippets.

`pkms rag ingest` accepts retrieval NDJSON directly. `pkms rag index` exports
current Org and Markdown documents from the resolved project root, ingests those records, and
removes stale indexed rows for records no longer present in the database root.
Use `pkms rag index --force-rebuild` to build a fresh SQLite index alongside
the current index and publish it after a successful rebuild. `pkms rag serve` starts a
foreground HTTP server and starts a background rebuild from the source selected
when the server was launched.

`pkms rag index` is text-only. It reports foreground rebuild progress to stderr
while keeping the final index summary on stdout, and rejects `--output-format`.

The default index path is `.data/pkms-rag.sqlite3`. Override it with `--rag-db`,
`PKMS_RAG_DB`, or `[rag].rag_db` in `~/.config/pkms.toml`. Relative `[rag]`
paths are resolved under `db_root`. The index is derived local state; source
notes remain the authority.

## Source Selection

With a local `.pkms.toml`, `pkms rag index` uses the project's corpus and the
same SQLite index as `pkms project index`. A project index takes its path from
`[rag].index_dir` in `.pkms.toml` and defaults to
`.data/pkms-rag.sqlite3`. Use `--project PATH` to select a root explicitly. Each root uses the same mixed index builder and progress reporting.

Use `pkms rag ingest` when you already have retrieval NDJSON and want to upsert
it into the selected RAG database:

```bash
pkms rag ingest retrieval-export.ndjson --rag-db .data/pkms-rag.sqlite3
```

`pkms rag serve` uses the resolved database root by default, and accepts
`--notes-root` or `--index-source` for one foreground server run.

Persistent RAG defaults live under `[rag]`:

```toml
[rag]
rag_db = ".data/pkms-rag.sqlite3"
embedding_model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
embedding_device = "auto"
# fastembed_model_dir = "models/paraphrase-multilingual-MiniLM-L12-v2"
```

## Embeddings

FastEmbed is the default embedding provider. `pkms-rag` builds FastEmbed with
rustls for Hugging Face model downloads and ONNX Runtime binary downloads. It
downloads model files on first use and then runs from its dependency-managed
local cache.

### GPU inference

`[rag].embedding_device` selects `auto` (default), `cpu`, or `gpu`.
`PKMS_RAG_EMBEDDING_DEVICE` overrides it for one process. In `auto` mode,
PKMS tries the configured model on an Intel GPU through OpenVINO. If the
plugin, GPU, or model is unavailable, PKMS uses the CPU. If a batch fails
on the GPU after initialization, PKMS retries it on the CPU and keeps
using the CPU for that embedding provider. Use `gpu` to require GPU
inference or `cpu` to select CPU inference explicitly.

GPU inference requires a compatible Intel compute driver and the
[OpenVINO execution-provider plugin](https://github.com/onnxruntime/onnxruntime-ep-openvino/blob/main/docs/QuickStart.md)
for ONNX Runtime. On x86-64 Linux, PKMS tries to load
`libonnxruntime_providers_openvino_plugin.so` in `LD_LIBRARY_PATH` and
standard system library directories. If the plugin is installed elsewhere, set
`PKMS_RAG_OPENVINO_PLUGIN` to the plugin's absolute path. CPU mode works
with the standard PKMS build and needs no OpenVINO installation.

To see device selection and fallback reasons on stderr, enable diagnostics:

```bash
PKMS_LOG=pkms_rag=debug pkms rag index
```

Changing the device keeps the configured model and index format. Indexing and
retrieval can use different devices with the same model.

### Local model files and index controls

Set `[rag].fastembed_model_dir` or `PKMS_RAG_FASTEMBED_MODEL_DIR` to load
FastEmbed model files from a local directory and skip Hugging Face downloads
during model initialization. The environment variable overrides the config
value when set. The directory must contain the files for the configured
`PKMS_RAG_EMBEDDING_MODEL` or `[rag].embedding_model`, including
`tokenizer.json`, `config.json`, `special_tokens_map.json`,
`tokenizer_config.json`, and the model file path FastEmbed expects for that
model, such as `onnx/model.onnx` for the default multilingual MiniLM model.

Use `PKMS_RAG_EMBEDDING_PROVIDER=hash` for deterministic local tests and
fixtures. The hash provider exposes `hashing-v1` embeddings with a fixed
dimension.

`pkms rag index` accepts index-run embedding controls:

```bash
pkms rag index --embedding-batch-size 128 --embedding-max-body-chars 8000
```

`--embedding-batch-size` controls the FastEmbed batch size. The default is 256.
`--embedding-max-body-chars` controls how much chunk body text is included in
embedding input. The default is 8000 characters. On an incremental build,
PKMS reuses a stored vector when the model, dimension, and exact embedding
input match. Changing the body limit can refresh vectors for unchanged
documents.

Embedding-related environment variables:

- `PKMS_RAG_EMBEDDING_PROVIDER`
- `PKMS_RAG_EMBEDDING_MODEL` (overrides `[rag].embedding_model`)
- `PKMS_RAG_FASTEMBED_MODEL_DIR` (overrides `[rag].fastembed_model_dir`)

Use the same provider and compatible model when querying an index that was
built with dense embeddings. `bm25` mode can search without using dense scores,
but `hybrid` and `dense` use the active embedding provider for the query vector.

## Commands

```bash
pkms rag status
pkms rag ingest retrieval-export.ndjson
pkms rag index
pkms rag index --force-rebuild
pkms rag index --embedding-batch-size 128 --embedding-max-body-chars 8000
pkms rag search "externalHostname"
pkms rag retrieve "agenda inspect tasks" --limit 5 --mode hybrid
pkms tags suggest 11111111-1111-4111-8111-111111111111
pkms tags suggest 12
pkms rag serve --host 127.0.0.1 --port 7337
```

`pkms rag search` uses SQLite FTS. `pkms rag retrieve` supports `hybrid`,
`bm25`, and `dense` modes. Text output separates results with blank lines; JSON
returns the full response object, and NDJSON emits one result per line for search
and retrieval. Each result includes the source path and line range, plus a
`uuid` for documents with an Org ID. Linked retrieval includes a
project-qualified `ref` with the section anchor when the passage belongs to
a section. Pipe either format into `get` or `open` to navigate to a passage.
Pipe Org results with UUIDs into `task list` to find tasks in those notes.
Each text retrieval result prints its source path and line range,
score and match reason, title, then snippet on separate lines.

Search, retrieval, and tag recommendations accept the shared note scope flags:

```bash
pkms rag search "retrieval" --include-tags project --without-dailies
pkms rag retrieve "retrieval" --exclude-tags archived --path-prefix roam/projects
pkms tags suggest 12 --without-dailies --modified-since 2026-08-01
```

All included tags must match exactly, while any excluded tag removes a result.
Relative path prefixes use the resolved `db_root`. `--modified-since` checks the
current source file represented by an indexed path, not the index timestamp; an
indexed record whose source file is unavailable does not match that filter.
Daily notes remain included by default on these RAG commands, and
`--with-dailies` conflicts with `--without-dailies`.

## Tag Recommendations

Use semantically similar indexed notes and headings to recommend tags already
present in the corpus:

```bash
pkms tags suggest 11111111-1111-4111-8111-111111111111
pkms tags suggest 12
pkms tags suggest 12 --limit 3 --neighbors 30
```

The command uses cleaned live target content as its dense-search query. Note
recommendations draw only from neighboring note filetags and exclude the target
note. Task recommendations draw only from heading-specific tags, exclude the
target subtree, and never copy inherited note filetags onto the heading.
Repeated chunks from one source note contribute only their best similarity to
each tag. Results contain a relative score, distinct-note support count, and up
to three evidence sources.

Both target kinds preview by default. Add recommendations explicitly:

```bash
pkms tags suggest 11111111-1111-4111-8111-111111111111 --apply
pkms tags suggest 12 --apply
```

Targets must be a full note UUID or canonical local `<ID>` task ID. Apply is
additive: existing tags are preserved. Notes receive a canonical
`#+filetags:` directive; local tasks receive heading tags through the existing
task mutation path. Unsupported targets are rejected. Source files remain
authoritative, and applying does not rebuild the RAG index automatically.

JSON returns one complete response. NDJSON emits one object per recommendation
under `suggestion`; use JSON when an empty recommendation response must still
produce a record. The command requires a non-empty index with embeddings for
the configured provider.

Use a token budget when passing retrieval output to an LLM context:

```bash
pkms rag retrieve "task system canonical IDs" \
  --limit 12 \
  --max-token-budget 2000 \
  --output-format json
```

Use NDJSON when another tool should consume individual results:

```bash
pkms rag search "org attach" --output-format ndjson
pkms rag retrieve "RAG HTTP API" --limit 5 --output-format ndjson
pkms rag retrieve "distributed mesh" --output-format ndjson | pkms task list --from-stdin
```

## HTTP API

`pkms rag serve` serves a local browser UI and HTTP API:

- `GET /health` returns service liveness.
- `GET /status` returns SQLite counts, embedding models, and freshness for the configured project source.
- `GET /index/status` returns background index progress.
- `POST /index/start` starts a background rebuild from the source selected when
  the server was launched.
- `POST /ingest` accepts retrieval NDJSON with `application/x-ndjson`.
- `POST /search` accepts `{"query":"...","limit":10}`.
- `POST /retrieve` accepts `{"query":"...","limit":10,"mode":"hybrid"}`.

In the browser UI, each result title links to `/?id=<note-id>` so the note opens
with the same rendered viewer used by `pkms serve` when the binary includes the
`web` feature. Without that feature, the UI leaves titles unlinked and direct
`/?id=<note-id>` requests fall back to the search UI.

The server is a foreground local process. It does not add a daemon, watcher, or
persistent service beyond the SQLite index selected by `--rag-db` or
`PKMS_RAG_DB` or `[rag].rag_db`. On startup it begins a rebuild from the
resolved database root or the one-run source passed to `pkms rag serve`.

Example API calls:

```bash
curl http://127.0.0.1:7337/status
curl -X POST http://127.0.0.1:7337/search \
  -H 'content-type: application/json' \
  -d '{"query":"externalHostname","limit":5}'
curl -X POST http://127.0.0.1:7337/retrieve \
  -H 'content-type: application/json' \
  -d '{"query":"agenda inspect tasks","limit":5,"mode":"hybrid"}'
```

## Troubleshooting

- If indexing fails during embedding setup, `pkms` prints the full error chain
  from the embedding provider. FastEmbed downloads the model on first use, so
  failures such as certificate verification errors, proxy connection errors,
  DNS errors, or HTTP status errors usually mean the process cannot reach the
  Hugging Face model repository from the current network.
- In restricted networks, use `[rag].fastembed_model_dir` or
  `PKMS_RAG_FASTEMBED_MODEL_DIR` with a locally downloaded model snapshot.
- In corporate TLS interception environments, install the corporate root CA in
  the OS trust store first:

  ```bash
  sudo cp corp-root-ca.crt /usr/local/share/ca-certificates/
  sudo update-ca-certificates
  ```

  Then verify normal tools trust the endpoint, for example
  `curl https://huggingface.co/`. FastEmbed currently reaches Hugging Face
  through dependency HTTP clients configured for rustls/webpki roots, so the OS
  trust store alone may still be insufficient for a corporate MITM root. If the
  download still fails, use `[rag].fastembed_model_dir` or
  `PKMS_RAG_FASTEMBED_MODEL_DIR` with a locally downloaded model snapshot.
- For deterministic local tests or environments where dense embeddings are not
  required, set `PKMS_RAG_EMBEDDING_PROVIDER=hash` for both indexing and
  retrieval.
- If `pkms rag serve` prints an address but retrieval returns no results, check
  `/index/status` and `pkms rag status --rag-db <path>` to confirm the rebuild
  completed and chunks were indexed.
- If two commands appear to use different indexes, pass the same `--rag-db`
  path explicitly, set `PKMS_RAG_DB`, or configure `[rag].rag_db`.
