# Project documentation

Run `pkms project` from the project root or a subdirectory. PKMS checks the
current directory and its parents for the nearest `.pkms.toml`. If it finds
no config, it uses the current directory. Use
`--path /path/to/project` to select a root explicitly. Build PKMS with `web`
for project commands and `web,rag` to include indexing and retrieval.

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
The file name within that directory is always `pkms-project-rag.sqlite3`.
For FastEmbed, set `embedding_provider = "fastembed"` and optionally set
`embedding_model` and `fastembed_model_dir`. Relative model directories
are resolved from the root. CLI retrieval flags override `mode`, `limit`,
and `max_token_budget`. The existing RAG embedding environment variables can
override the provider, model, and model directory for a run. Project
commands read their project settings independently of the personal config.
The same file can declare outgoing [workspace links](configuration.md#linked-workspaces)
for linked commands. The `pkms project` commands operate on the selected
project's own documents and index.

## Check, search and follow links

```bash
pkms project check --output-format json
pkms project search "search phrase" --path-prefix docs --limit 5
pkms project links docs/guide.md --output-format json
pkms project backlinks docs/guide.md --output-format json
pkms serve --path . docs/guide.md
```

Check returns exit 1 when it reports a finding. Read the JSON even when the
status is 1. Its `diagnostics` array includes the source, target, reason and
source line when available. `--path-prefix` checks links originating under a
directory or in one file, while resolving targets across the whole root.

The project scanner follows the web viewer's discovery rules for Org and
Markdown, including local ignore rules. It checks declared local file
and section links, Org IDs and the optional relation overlay. Existing
ignored or out-of-project targets and directories lacking a documentation
entry are reported as navigation findings. Remote links are skipped. Plain
text files registered in the overlay are searchable, and relationships for
those files come from the overlay. PDF page links are checked with Poppler's
`pdfinfo` if it can read the file. The report lists any PDF whose page count
could not be read.

Search matches a literal case-insensitive phrase in a path, title, heading or
line and returns project-relative coordinates. Hits inside a marked PDF page
include the resolved PDF path and physical page. Use search to resolve a
citation key, filename or phrase. Pass the exact returned path or a unique
exact title to links or backlinks, for example `pkms project backlinks "Rotation plan"`. Output includes resolved asset fragments and the source locations
of optional overlay evidence. [Project browsing and the relation overlay](web.md#browse-a-project)
describes the discovery policy and configuration.

## Build and search the retrieval index

```bash
pkms project status --output-format json
pkms project index
pkms project retrieve "query in natural language" --limit 5 --output-format json
pkms project retrieve '"specific term"' --mode bm25 --path-prefix docs
```

Status reports drift as `source.missing_notes`, `source.changed_notes` and
`source.orphaned_index_notes`. When any is nonzero, run index, then check
status again and repeat the retrieval. Index refreshes changed
passages and removes rows for files that are no longer in the corpus. The
default database is `.data/pkms-project-rag.sqlite3` under the project root.
The project commands do not use the personal Org database or its RAG path.
With a local `.pkms.toml`, `pkms rag index --force-rebuild` also works from
the project root or a subdirectory and recreates the same project index.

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
