# Configuration

`pkms` reads persistent settings from `~/.config/pkms.toml`. Unknown TOML
fields are rejected, so keep only the keys documented here. Command-line flags
and environment variables override config values only where noted.

Place `.pkms.toml` at a project root to select that project when running PKMS
from the root or any subdirectory. An empty file is enough. If multiple
ancestors have a config, the nearest one wins. Use the repository-local
[project settings](project.md#project-settings) to configure RAG and links.

## Personal Config Example

This example shows settings for a single Org database. Set column defaults
with either a top-level `columns = [...]` list or the source-specific
`[columns.*]` sections shown below.

```toml
default_project = "/home/user/Documents/org"
new_notes_dir = "roam"
daily_notes_dir = "roam/daily"
ignore_patterns = [".attach", "*.bak"]

# Alternative global task table default:
# columns = ["Id", "Date", "State", "Type", "Prio", "Tags", "Project", "Note", "Heading"]

[columns.pkms]
tasks = ["Id", "State", "Prio", "Tags", "Note", "Heading"]
agenda = ["Id", "Date", "State", "Type", "Prio", "Tags", "Note", "Heading"]

[tasks]
inbox = "Inbox"

[agenda]
open_todo_states = ["TODO", "WAITING", "IN-PROGRESS"]
closed_todo_states = ["DONE"]

[rag]
rag_db = ".data/pkms-rag.sqlite3"
embedding_model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
fastembed_model_dir = "models/paraphrase-multilingual-MiniLM-L12-v2"
```

Generate a starter file with `pkms init-config`, or write a `default_project` value at
generation time with `pkms init-config --project PATH`.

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
| `ignore_patterns` | - | - | Glob-style patterns skipped during recursive `.org` discovery. |

Relative `new_notes_dir` and `daily_notes_dir` values resolve against the
effective db root. When `--project` or `PKMS_PROJECT_ROOT` overrides the configured default,
absolute values inside the configured default root are re-rooted onto the selected
database (`/notes/roam` becomes `<--project>/roam`), and absolute values outside it
fall back to the defaults, so an explicit database never receives new notes
in another one.

Tasks, note creation, and other single-database commands use the selected
project's Org files and default note directories. Workspace-aware commands
also follow the project's outgoing links.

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
are resolved under `db_root`; environment path overrides are used as written.

| Configuration option | Environment variable | CLI flag | Notes |
|---|---|---|---|
| `[rag].rag_db` | `PKMS_RAG_DB` | `pkms rag <cmd> --rag-db PATH` | SQLite index path. Resolution order is CLI, env, config, then `.data/pkms-rag.sqlite3`. |
| `[rag].embedding_model` | `PKMS_RAG_EMBEDDING_MODEL` | - | FastEmbed model name. The environment variable overrides the config value. |
| `[rag].embedding_device` | `PKMS_RAG_EMBEDDING_DEVICE` | - | FastEmbed device. `auto` (default) tries an OpenVINO GPU and falls back to CPU. `cpu` selects CPU. `gpu` requires GPU inference. |
| - | `PKMS_RAG_OPENVINO_PLUGIN` | - | Absolute path to the optional OpenVINO execution-provider library. See [GPU inference](rag.md#gpu-inference). |
| `[rag].fastembed_model_dir` | `PKMS_RAG_FASTEMBED_MODEL_DIR` | - | Local FastEmbed model directory. The environment variable overrides the config value. |
| - | `PKMS_RAG_EMBEDDING_PROVIDER` | - | Embedding provider: `fastembed` by default, or `hash` for deterministic local tests and fixtures. |
| - | - | `pkms rag index --embedding-batch-size N` | FastEmbed batch size for one index run. Defaults to `256`. |
| - | - | `pkms rag index --embedding-max-body-chars N` | Maximum body characters included in embedding text for one index run. Defaults to `8000`. |
| - | - | `pkms rag serve --notes-root PATH` | One-run org notes root override for the foreground RAG server. |
| - | - | `pkms rag serve --index-source PATH` | One-run retrieval NDJSON source override for the foreground RAG server. |
| - | - | `pkms rag serve --host HOST` | RAG HTTP bind host. Defaults to `127.0.0.1`. |
| - | - | `pkms rag serve --port PORT` | RAG HTTP bind port. Defaults to `7337`. |

`pkms rag index` is text-only. In a project selected by `.pkms.toml`, it
indexes project documents with the local settings and index directory. It
requires both `web` and `rag` for this mode. With an explicit database or
outside a project, it indexes the resolved Org database.
`pkms rag serve` uses the resolved Org root unless
`--notes-root` or `--index-source` is passed for that foreground server run.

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

Put the personal database's outgoing links in `~/.config/pkms.toml`.
Each entry maps a source name to a local workspace directory.

```toml
default_project = "/home/user/Documents/org"

[links]
phd = "~/work/phd"
all-scenario = "~/work/all-scenario"
```

A project declares its own outgoing links in its root `.pkms.toml`. For
example, `~/work/phd/.pkms.toml` can link back to the personal database and
to all-scenario.

```toml
[links]
pkms = "~/Documents/org"
all-scenario = "../all-scenario"
```

Paths can be absolute, start with `~/`, or be relative to the file that
declares them. PKMS follows the links recursively and visits each canonical
directory once, including when links form a cycle or use symbolic links.
A source name must identify a single directory in the selected workspace.
A project with no outgoing links can omit the table. Links to the personal
`db_root` use the settings in `pkms.toml`; projects keep their RAG settings
in their own `.pkms.toml`. Linked CLI reads, including `check` and
`validate`, scan Markdown and Org in project sources with the default build.
The same linked inventory also scans Markdown in the configured personal
root. Discovery honors ignore files inside each root and the root's
`ignore_patterns` filename globs. A local `.pkms.toml` can set those globs
for its owning root. For the configured personal root, the user config
provides the globs when the local config omits them.

The viewer and the separate `project` command still use the `web` feature.

For [supported commands](commands.md#linked-workspaces), PKMS selects the
nearest directory with `.pkms.toml`. It uses that root's alias from the user
links when available, or its directory name. If no local config is found, PKMS
can also select an enclosing project named in the user links. Otherwise, the user `[links]`
table enables the personal workspace. Run `pkms info` to see the effective
sources and the chain by which PKMS reached each one.

Use `--workspace pkms` or `--workspace NAME` with a name from the user links
to select a workspace explicitly. `--project`, `PKMS_PROJECT_ROOT`, and `serve --path`
bypass automatic workspace selection. For example, use `pkms --project PATH check`
to check only that Org database. Indexing and mutations operate on a single
owning source.

The `[sources.NAME]` and `[workspaces.NAME]` registry is also supported for
explicit `--workspace` selection. Each registered source sets `root` and
can set `kind` (`org` or `project`), `include_paths`, `ignore_patterns`,
or `rag_db`. Each registered workspace sets `home` and optional `imports`.

```sh
pkms query "research model"
pkms --workspace pkms query "research model" --source phd
pkms --workspace phd resolve --title "research model"
pkms --workspace phd get all-scenario:docs/guide.md
pkms query "research model" --output-format ndjson | pkms get --from-stdin
pkms --workspace pkms get pkms:topic.org --links
pkms --workspace phd open all-scenario:docs/guide.md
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
