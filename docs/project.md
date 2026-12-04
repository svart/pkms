# Projects

Use the same commands in any PKMS project. PKMS selects the nearest parent
directory containing `.pkms.toml`, or the configured default project when no
marker is present. Use `pkms --project PATH <command>` for explicit selection.
Use the `web` feature for the viewer and the `rag` feature for retrieval.

## Project settings

Put shared RAG settings in `.pkms.toml` at the project root. For example, an
offline keyword index can use these settings:

```toml
[rag]
embedding_provider = "hash"
mode = "bm25"
limit = 10
max_token_budget = 4000
```

All fields are optional. `index_dir` is relative to the project root and
defaults to `.data`.
The file name within that directory is always `pkms-rag.sqlite3`.
For FastEmbed, set `embedding_provider = "fastembed"` and optionally set
`embedding_model` and `fastembed_model_dir`. Relative model directories
are resolved from the root. CLI retrieval flags override `mode`, `limit`,
and `max_token_budget`. The existing RAG embedding environment variables can
override the provider, model, and model directory for a run. Project
commands read their project settings independently of the personal config.
The same file can declare outgoing [workspace links](configuration.md#linked-workspaces)
for linked commands.

## Check, search and follow links

```bash
pkms check --output-format json
pkms query "search phrase" --path-prefix docs --limit 5
pkms get docs/guide.md --links --output-format json
pkms serve docs/guide.md
```

Check returns exit 1 when it reports a finding. Read the JSON even when the
status is 1. Use `--path-prefix` to check findings originating under one
directory or file while keeping the full catalog available to resolve links.
The catalog checks local files and sections, Org IDs, PDF pages when Poppler
can read their page count, and the optional relation overlay.

Query matches paths, titles, headings, and text. A text match can include a
PDF page citation when an Org source marks that passage. Use the returned
reference with `get --links` to see outgoing links, backlinks, and citation
evidence. The [viewer guide](web.md#browse-a-project) describes discovery and
the relation overlay.

## Build and search the retrieval index

```bash
pkms rag status --output-format json
pkms rag index
pkms rag retrieve "query in natural language" --limit 5 --output-format json
pkms rag retrieve '"specific term"' --mode bm25 --path-prefix docs
```

Status reports drift for each source under `sources`. Check `missing_notes`,
`changed_notes`, and `outside_scope_notes`. Rebuild the affected source's
index at its owning project, then check status and repeat the retrieval. Index refreshes changed
passages and removes rows for files that are no longer in the corpus. The
default database is `.data/pkms-rag.sqlite3` under the project root.
Run `pkms rag index --force-rebuild` in the project or select its root
explicitly to rebuild its index.

Project retrieval indexes discovered text by section and returns cited line
ranges. Standalone `pdf:` markers in Org source companions are kept with the
passages they introduce. PDFs themselves remain linked assets. Use `bm25` for names and technical terms. Put double quotes inside the query
to match a phrase in BM25. Use `hybrid` for broader discovery. BM25
queries work without initializing an embedding model. Indexing and dense
retrieval use the regular RAG embedding provider and honor
`PKMS_RAG_EMBEDDING_PROVIDER`, `PKMS_RAG_EMBEDDING_MODEL` and
`PKMS_RAG_FASTEMBED_MODEL_DIR`. The built-in hash provider can build an
offline index for keyword retrieval. Set `PKMS_RAG_EMBEDDING_PROVIDER=hash`
for the index command and for any retrieval using its embeddings, or put
the provider in `.pkms.toml`.
