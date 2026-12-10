# Configuration

`pkms` reads persistent settings from `~/.config/pkms.toml`. Unknown TOML
fields are rejected, so keep only the keys documented here. Command-line flags
and environment variables override config values only where noted.

Place `.pkms.toml` at a project root to select that project when running PKMS
from the root or any subdirectory. An empty file is enough. If multiple
ancestors have a config, the nearest one wins. Use the repository-local
[project settings](project.md#project-settings) to configure RAG and links.

## Example Project Layout

In `~/.config/pkms.toml`, select the project PKMS opens from directories without
a local marker. This file can also supply application-wide embedding defaults.

```toml
default_project = "~/Documents/org"

[rag]
embedding_model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
```

Generate a starter user config with `pkms init-config --project ~/Documents/org`.

In `~/Documents/org/.pkms.toml`, set note locations, Org task settings, and
outgoing links for the personal project.

```toml
new_notes_dir = "roam"
daily_notes_dir = "roam/daily"
ignore_patterns = [".attach", "*.bak"]

[columns.pkms]
tasks = ["Id", "State", "Prio", "Tags", "Note", "Heading"]
agenda = ["Id", "Date", "State", "Type", "Prio", "Tags", "Note", "Heading"]

[tasks]
inbox = "Inbox"

[agenda]
open_todo_states = ["TODO", "WAITING", "IN-PROGRESS"]
closed_todo_states = ["DONE"]

[links]
phd = "~/work/phd"
all-scenario = "~/work/all-scenario"
```

A marker at `~/work/all-scenario/.pkms.toml` is enough to select that project
from anywhere under its root. With the defaults, Org and Markdown are indexed
together in `~/work/all-scenario/.data/pkms-rag.sqlite3`. Add settings there
when that project needs its own scan rules or index directory.

In `~/work/phd/.pkms.toml`, configure PhD's index and the projects it can
search.

```toml
[rag]
index_dir = ".data"
mode = "bm25"

[links]
org = "~/Documents/org"
all-scenario = "../all-scenario"
```

Run `pkms info` from each root to confirm selection and links. To try a build
in isolation, choose an unused SQLite filename in a temporary directory, then
pass the same path to both commands.

```bash
index_dir=$(mktemp -d)
PKMS_RAG_EMBEDDING_PROVIDER=hash pkms rag index --force-rebuild --rag-db "$index_dir/project.sqlite3"
pkms rag retrieve "search phrase" --mode bm25 --rag-db "$index_dir/project.sqlite3"
```

## Database And Note Paths

These options identify the org-roam database and the directories used for new
notes and daily notes. Relative directory values are resolved under the chosen project root.
The default project path itself is relative to the user config file. The
root's `.pkms.toml` can set `new_notes_dir`, `daily_notes_dir`, and
`ignore_patterns`, and supplies its own `[agenda]`, `[tasks]`, and
`[columns]` settings when present.

| Configuration option | Environment variable | CLI flag | Notes |
|---|---|---|---|
| `default_project` | `PKMS_PROJECT_ROOT` | global `--project PATH` | Automatic database selection uses `--project`, then `PKMS_PROJECT_ROOT`, then the nearest `.pkms.toml` directory, then the configured `default_project`. |
| `new_notes_dir` | - | - | Directory for `pkms new --create`. Defaults to `roam`. |
| `daily_notes_dir` | - | - | Directory for daily notes when `[tasks].inbox = "daily"`. Defaults to `new_notes_dir`. |
| `ignore_patterns` | - | - | File and directory globs excluded during document discovery and RAG indexing. |

Add `ignore_patterns` at the top level of the project's `.pkms.toml`, before
any table such as `[rag]`. PKMS 3.7.0 and later support path globs. A pattern
with a slash is relative to the directory containing `.pkms.toml`. Use `./`
to anchor a single name at that root. Plain names and globs without a slash
match file and directory names at any depth. When a directory matches, PKMS
skips its entire subtree.

```toml
ignore_patterns = ["./features", "docs/generated", "*.bak"]
```

This skips the top-level `features` directory, the `docs/generated` directory,
and any entry whose name ends in `.bak`. Within a path glob, `*` stays within one
path component and `**` can match across directories. Patterns from the user
config apply relative to each project's root when the project omits the list.

Run `pkms info` from the project to confirm the selected root and the active
patterns. To test an exclusion, run `pkms query --title --path-prefix features
"Known document title"`, using a title that matched in that directory before
the change. The query should now return no results.

If the project uses RAG, `pkms rag status` reports whether the existing index
contains documents outside the new scope. Run `pkms rag index` from the
project to remove those entries. See [RAG indexing](rag.md#source-selection).

Relative `new_notes_dir` and `daily_notes_dir` values resolve against the
effective db root. When `--project` or `PKMS_PROJECT_ROOT` overrides the configured default,
absolute values inside the configured default root are re-rooted onto the selected
database (`/notes/roam` becomes `<--project>/roam`), and absolute values outside it
fall back to the defaults, so an explicit database never receives new notes
in another one.

Tasks, note creation, and other single-database commands use the selected
project's Org files and default note directories. Workspace-aware commands
also follow the project's outgoing links.

## Link checks

Set this in a project's `.pkms.toml` to allow multiple links from a document
to the same destination.

```toml
[check]
allow_overlinks = true
```

The default is `false`. Each source in a linked workspace uses its own
setting. It applies to plain `pkms check` and to `pkms validate`.
Run `pkms check --overlinks` to check repeated links explicitly.

## Tasks, Agenda, And Columns

These options control local task state handling, the default PKMS inbox, and
task table columns. Available task columns are `Id`, `Date`, `State`, `Type`,
`Prio`, `Tags`, `Project`, `Note`, and `Heading`.

| Configuration option | Environment variable | CLI flag | Notes |
|---|---|---|---|
| `columns` | - | `pkms task list --columns COLS`, `pkms task agenda --columns COLS`, `pkms task inbox --columns COLS` | Global default task table columns. CLI values replace the configured set, or use `+Column`/`-Column` adjustments. |
| `[columns.pkms].tasks` | - | `pkms task list --columns COLS`, `pkms task inbox --columns COLS` | Default columns for local PKMS task lists and inbox views. |
| `[columns.pkms].agenda` | - | `pkms task agenda --columns COLS` | Default columns for local PKMS agenda-style views. |
| `[tasks].inbox` | - | - | Inbox note for `pkms task inbox` and default `pkms task add`. Use `daily` to append under today's daily note `* Inbox` heading. |
| `[agenda].open_todo_states` | - | - | States treated as active tasks throughout note parsing, graph search, statistics, and task commands. Defaults to `["TODO"]`. |
| `[agenda].closed_todo_states` | - | - | States treated as completed tasks throughout note parsing, graph search, statistics, and task commands. Defaults to `["DONE"]`. These state lists affect canonical task ID ordering. |

An uppercase word at the start of a heading is a TODO state only when it occurs
in one of these lists. For example, `* API design` remains an ordinary heading
unless `API` is configured as a state. This interpretation is shared by
`resolve --todos`, `query --todos`, `get --headings`, `stats --todos`, and the
`task` namespace.

## RAG Retrieval

RAG options require a binary built with `--features rag`. Relative `[rag]` paths
are resolved under the selected project root. Environment path overrides are used as written.

| Configuration option | Environment variable | CLI flag | Notes |
|---|---|---|---|
| `[rag].index_dir` in `.pkms.toml` | - | `pkms rag <cmd> --rag-db PATH` | Override the full SQLite path with the flag or choose its containing directory in the project config. The default is `.data/pkms-rag.sqlite3` below the selected root. |
| `[rag].embedding_model` | `PKMS_RAG_EMBEDDING_MODEL` | - | FastEmbed model name. The environment variable overrides the config value. |
| `[rag].embedding_device` | `PKMS_RAG_EMBEDDING_DEVICE` | - | FastEmbed device. `auto` (default) tries an OpenVINO GPU and falls back to CPU. `cpu` selects CPU. `gpu` requires GPU inference. |
| - | `PKMS_RAG_OPENVINO_PLUGIN` | - | Absolute path to the optional OpenVINO execution-provider library. See [GPU inference](rag.md#gpu-inference). |
| `[rag].fastembed_model_dir` | `PKMS_RAG_FASTEMBED_MODEL_DIR` | - | Local FastEmbed model directory. The environment variable overrides the config value. |
| - | `PKMS_RAG_EMBEDDING_PROVIDER` | - | Embedding provider: `fastembed` by default, or `hash` for deterministic local tests and fixtures. |
| - | - | `pkms rag index --embedding-batch-size N` | FastEmbed batch size for one index run. Defaults to `256`. |
| - | - | `pkms rag index --workspace` | Index the selected project and all recursively linked projects using each project's local settings. |
| - | - | `pkms rag index --embedding-max-body-chars N` | Maximum body characters included in embedding text for one index run. Defaults to `8000`. |
| - | - | `pkms rag serve --index-source PATH` | One-run retrieval NDJSON source override for the foreground RAG server. |
| - | - | `pkms rag serve --host HOST` | RAG HTTP bind host. Defaults to `127.0.0.1`. |
| - | - | `pkms rag serve --port PORT` | RAG HTTP bind port. Defaults to `7337`. |

`pkms rag index` is text-only. It indexes Org and Markdown in the selected project
using its local settings. With `--workspace`, it also indexes linked projects
using their own local settings. `pkms rag serve` uses the selected root by
default and accepts `--index-source` to rebuild from retrieval NDJSON.

## Diagnostics And Output

Diagnostics are disabled by default and are written to stderr, so command stdout
remains parseable for text, JSON, and NDJSON consumers.

| Configuration option | Environment variable | CLI flag | Notes |
|---|---|---|---|
| - | `PKMS_LOG` | - | Enables internal logs. `1` and `true` mean `debug`; `0`, `false`, and an empty value disable logs. Also accepts `tracing-subscriber` env-filter directives such as `pkms::config=debug`. |
| - | `PKMS_LOG_FORMAT` | - | Set to `json` for JSON log records. Any other value uses text logs. |
| - | `COLUMNS` | - | Overrides detected terminal width for adaptive task table layout. |
| - | `TERM`, `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE` | - | Standard terminal color controls used for text styling. |
| - | - | global `--output-format FMT` | Selects stdout format: `text`, `json`, or `ndjson` where supported. |

Examples:

```bash
PKMS_LOG=debug pkms --project ~/Documents/org task agenda
PKMS_LOG=pkms::config=debug pkms info
PKMS_LOG_FORMAT=json PKMS_LOG=debug pkms --output-format json info
```

## SSH File-Link Checks

SSH file-link checks require a binary built with `--features ssh` and run only
when requested. There is no `[ssh]` configuration section.

| Configuration option | Environment variable | CLI flag | Notes |
|---|---|---|---|
| - | - | `pkms check --remote-file-links` | Enables remote SSH `file:` link checks for one run. |
| - | `USER`, `LOGNAME` | - | Default SSH username when a remote file link omits the user. `USER` is tried first. |

SSH checks use strict `~/.ssh/known_hosts` verification and non-interactive
public-key authentication. Standard passwordless identity files under `~/.ssh/`
and the SSH agent are tried automatically. Password, passphrase, and
keyboard-interactive prompts are never attempted.

## Linked workspaces

Declare outgoing links in each project’s root `.pkms.toml`. See the
[example project layout](#example-project-layout) for a three-project setup.

Paths can be absolute, start with `~/`, or be relative to the file that
declares them. PKMS follows links recursively and visits each canonical
directory once. An alias identifies one source in the selected catalog.
Each root owns its scan rules and index settings. Read commands can use the
linked catalog. Indexing and edits operate on the selected owning project.
Run `pkms info` to see the active root, sources, and how each was reached.

```sh
pkms query "research model"
pkms --project ~/Documents/org query "research model" --source phd
pkms --project ~/work/phd resolve --title "research model"
pkms --project ~/work/phd get all-scenario:docs/guide.md
pkms query "research model" --output-format ndjson | pkms get --from-stdin
pkms --project ~/work/phd open all-scenario:docs/guide.md
```

Bare Org IDs and relative paths on the command line resolve in the workspace's
home source.
Use `source:ID` or `source:relative/path` for an imported destination. Workspace
title resolution covers all visible sources. Use `resolve --uuid source:ID`
when looking up an imported Org ID. Search records carry a `ref` field that
can be passed directly to `get`.
The same records can be piped into `open --from-stdin` to open the matched
line in the editor. Org `id:` links inside documents resolve relative to the
owning source. Declared Org file links can point to another visible source.
