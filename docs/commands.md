# Command Reference

Run `pkms <command> --help` for the authoritative flag list. This page groups
the main commands and common options.

For task-oriented recipes, start with [Scenario Guide](scenarios.md). For
database maintenance workflows, see
[Note Database Commands](note-database-commands.md).

## Global Flags

| Flag | Description |
|------|-------------|
| `--project PATH` | Path to org-roam database root. Overrides config. |
| `--output-format FMT` | `text`, `json`, or `ndjson`. |

## Linked workspaces

The active workspace applies to `info`, `query`, `resolve`, `get`, `open`,
`path`, local `check`, `validate`, `stats`, `orphans`, `suggest`,
`mentions`, tag listing, `rag status`, `rag search`, `rag retrieve`,
and `serve`. Run `pkms info` to see which sources are visible from the current
directory.

```bash
pkms info
pkms --project ~/Documents/org query "workflow" --source all-scenario
pkms get all-scenario:docs/guide.md --links
pkms validate all-scenario:docs/guide.md
pkms check --file-links
pkms stats --hubs
pkms suggest all-scenario:docs/guide.md
pkms mentions --incoming all-scenario:docs/guide.md
pkms tags
```

Workspace `query` matches a literal case-insensitive phrase in document
metadata or on a line. Use `--source NAME` to restrict the search.
`pkms open TARGET` opens a workspace document in the editor.
Pipe search or retrieval NDJSON into `pkms open --from-stdin` to open the
returned source locations.

In a workspace, `check`, `validate`, `stats`, `orphans`, `path`, and
`suggest` use the active document graph. A document with no resolved
incoming or outgoing document links is an orphan. Hubs count distinct
neighboring documents. Suggestions score direct links, shared tags, and
shared title terms. Check diagnostics include the declaring source and
line. `get --heading TITLE` selects an exact section title in an Org or
Markdown document. Run remote checks, tag suggestions, authoring, repairs,
and task mutations against their owning source.

See [workspace configuration](configuration.md#linked-workspaces) and
[workspace output](json-output.md#project-navigation-output).

Use `check --path-prefix <path>` to check findings originating under one file or
directory while keeping the full catalog available to resolve targets. Its
structured output includes PDF page coverage and unreadable page counts.
Literal `query` includes matching paths and returns the heading and PDF page
citation with each content match when available.

## Health

```bash
pkms check
pkms check --stats
pkms check --id-links
pkms check --file-links
pkms check --remote-file-links
pkms check --attachment-links
pkms check --filetags
pkms check --self-links
pkms check --overlinks
pkms check --cross-links <note-a> <note-b>
pkms validate <target>
```

`check` scans the database and returns exit code 1 when issues are found.
`validate` checks one note or reads targets from NDJSON stdin with
`--from-stdin`.

The CLI validates local file and directory links against the filesystem.
Relative targets are resolved from the document, and `~/` expands to the
current user's home directory. Symlink targets are followed and inaccessible
targets are reported. If a relative path is missing beside a document, PKMS
also checks locations where the project exposes that document by symlink.
Directories can pass validation without a README or index. Links to files
outside the inventory still have their supported section or line targets
checked. Only cataloged documents contribute graph links and backlinks. The
web viewer applies its project scope when serving document links and assets.

For Markdown, PKMS also recognizes heading anchors from standalone mdBook
`{{#include path.md}}` directives that include a whole Markdown file in the
same project inventory. PKMS reports the include directive as the destination line
in the chapter. Org `file:…::*Heading` links can match a full heading
starting with an uppercase word.

To allow repeated links, set `check.allow_overlinks = true` in the
[project configuration](configuration.md#link-checks).

Both `validate` and `check --file-links` check local Org PDF links such as
`[[pdf:../papers/Survey.pdf::5][Survey, p. 5]]`. Relative paths start at the
note's directory. Both commands check that the file exists and that any page
number is positive. When `pdfinfo` can read the file, they also check that
the page exists. Each command reads PDF metadata once per file.

`check --remote-file-links` is explicit network access for SSH `file:` links
and requires a binary built with `--features ssh`. It implies file-link output
but does not imply attachment checks. Supported targets use TRAMP-style SSH
syntax with absolute remote paths:

```org
[[file:/ssh:host:/absolute/path]]
[[file:/ssh:user@host:/absolute/path]]
[[file:/ssh:user@host#222:/absolute/path::needle]]
```

Without `--remote-file-links`, SSH `file:` targets are skipped instead of being
treated as local absolute paths. `validate` is local-only and also skips SSH
file targets.

SSH checks use strict `~/.ssh/known_hosts` verification and passwordless
public-key authentication only. Standard identity files and the SSH agent are
tried automatically. Password and keyboard-interactive prompts are not used.
The JSON report lists SSH findings in `issues` under `remote_file_link`.
The `error_kind` distinguishes a missing target from authentication,
host-key, network, timeout, and unsupported syntax errors.

## Lookup and Search

```bash
pkms resolve --uuid <uuid>
pkms resolve --title <title>
pkms resolve --title <title> --exact
pkms resolve --title <title> --word
pkms resolve --title <title> --title <title2>
pkms resolve --tags "tag1,tag2"
pkms resolve --title <title> --todos
pkms query "search terms"
pkms query "search terms" --title
pkms query "search terms" --tags
pkms query "search terms" --content
pkms query "search terms" --todos
pkms query "search terms" --max-matches-per-note 5
pkms query "search terms" --all-matches
```

Query output includes at most three content matches per note by default and
reports the uncapped number as `content_matches_total`. Use a positive
`--max-matches-per-note N` to change the bound or `--all-matches` to disable it.

`resolve`, `query`, `orphans`, `suggest`, `rag search`, `rag retrieve`, and
`tags suggest` share `--include-tags`, `--exclude-tags`, `--path-prefix`,
`--with-dailies`, `--without-dailies`, and `--modified-since`. Include tags use
all-match semantics, exclude tags use any-match semantics, and tag matching is
exact. The daily-note flags conflict. `--modified-since` accepts `YYYY-MM-DD`
in UTC or an RFC 3339 timestamp and checks current source file metadata.

## Navigation

```bash
pkms get <target>
pkms get <target> --links
pkms get <target> --heading "Section title"
pkms get <target> --headings --no-content
pkms path <from> <to>
```

Targets may be UUIDs, note titles, or file paths unless a command says
otherwise.

When built with `--features web`:

```bash
pkms serve [target]
pkms serve --open
pkms serve --settings-profile review
pkms serve <target> --port 0
pkms serve <target> --open
pkms serve docs/guide.md
pkms --project . serve [project-relative-target]
```

See [Web Viewer](web.md) for build/run instructions and local file-serving
rules.

`serve` starts a foreground local HTTP server. With no target, its startup URL
opens the global graph on a loopback bind. With a target, it opens the selected
note or Markdown file. When the requested port is occupied, the viewer tries
the next available port and reports it in the startup URL.

- Internal Org IDs and cross-format file links navigate to qualified
  documents and sections in the active project catalog.
- Local `file:` and `attachment:` links are served only when the rendered note
  declares the exact link. `file:` targets must resolve under the database root;
  `attachment:` targets must resolve under the supported org-attach roots.
- Markdown images and file links resolve relative to the Markdown file's
  directory or from an absolute path, and only declared targets are served.
- Free-standing `http://` and `https://` URLs become clickable after org links
  are resolved.
- Org tables, tag chips, planning badges, Syntect source highlighting, and
  static KaTeX formula HTML are rendered server-side.
- The note header includes an "Open in Emacs" button using the same
  `emacsclient -n` editor path as task opening.
- Floating contents and backlink panels are open by default on wide viewports
  and collapsed on constrained viewports.
- Hovering over an internal note link opens a scrollable note preview after a
  short delay.

`<target>` may also be any readable `.org`, `.md`, or `.markdown` file path,
including a path outside the database root. Files outside the Org graph keep
the contents panel and open in Emacs at line 1, but omit backlinks, UUID/tag
metadata, and hover previews. Graph-backed Org notes retain the complete view.
Raw Markdown HTML is escaped.
Language-tagged fenced Markdown blocks use syntax highlighting, including
`c++`. In Org files, backtick-delimited inline code is styled like `~code~`.

## Tags

```bash
pkms tags
pkms tags --output-format json
pkms tags suggest 11111111-1111-4111-8111-111111111111
pkms tags suggest 12 --limit 3 --neighbors 30
pkms tags suggest 12 --apply
```

`pkms tags` lists tags with their usage counts, sorted by count descending and
then tag name. A use is one direct filetag assignment on a note or one direct
tag assignment on a heading; inherited tags are not counted again. JSON wraps
entries in `tags`, while NDJSON emits one `{tag,count}` entry per line.

`pkms tags suggest` requires the `rag` feature and an indexed corpus. It accepts
only full note UUIDs and canonical local task IDs so target interpretation is
unambiguous.

## Project documentation

Use `check`, `query`, and `get --links` to work with the mixed catalog. Build
and query each root's index through `rag`. See the [project guide](project.md)
for configuration and examples.

## RAG Retrieval

See [RAG Retrieval](rag.md) for architecture, index storage, embedding provider
configuration, and HTTP API details.

When built with `--features rag`:

```bash
pkms rag status
pkms rag ingest retrieval-export.ndjson
pkms rag index
pkms rag index --workspace
pkms rag index --force-rebuild
pkms rag index --embedding-batch-size 128 --embedding-max-body-chars 8000
pkms rag search "externalHostname"
pkms rag retrieve "agenda inspect tasks" --limit 5 --mode hybrid
pkms rag serve --host 127.0.0.1 --port 7337
```

`pkms rag` builds and queries a SQLite retrieval index for the selected project.
The default is `.data/pkms-rag.sqlite3` in that project. Set `[rag].index_dir`
in `.pkms.toml` to choose another directory, or pass `--rag-db PATH` to
choose a SQLite file explicitly.

`pkms rag status` compares the current source with the index and displays the
last successful full rebuild in UTC. Default JSON reports each source under
`sources`, with `last_indexed_at` in Unix seconds or `null` before the first
completed rebuild.

`pkms rag index` rebuilds from the selected project's Org and Markdown
documents. Add `--workspace` to index the selected project and all recursively
linked projects once each, using their own settings and index paths. Projects
are processed sequentially. If a project's indexing fails, the command
continues with the remaining projects and exits nonzero after reporting the
results. `--workspace` accepts `--force-rebuild` and conflicts with `--rag-db`.

Use `pkms rag ingest retrieval-export.ndjson` to upsert retrieval NDJSON.

`pkms rag index --force-rebuild` builds a fresh SQLite index alongside the current
index and publishes it after a successful rebuild.

`pkms rag index --embedding-batch-size N` controls FastEmbed batch size for one
index run. `--embedding-max-body-chars N` controls how much chunk body text is
included in embedding input for one index run.

`pkms rag index` is text-only. It writes index diagnostics to stderr, prints
the final summary to stdout, and rejects `--output-format`.

`pkms rag retrieve` returns cited chunks with `hybrid`, `bm25`, or `dense`
scoring. Text output separates results with blank lines; JSON returns the full
response, and NDJSON emits one result per line. RAG search and retrieve results
include `uuid` for the source note so they can be piped to note-target consumers.
Each text result prints its source path and line range, score and match reason,
title, then snippet on separate lines.

When the RAG feature is enabled, `pkms tags suggest` uses dense similarity to
recommend tags that already exist in the indexed corpus. Targets are either a
full note UUID or a canonical local `<ID>` task ID.
The default is a five-tag preview over twenty similar chunks. `--apply` adds the
recommendations without removing current tags. Note recommendations use
filetags, while task recommendations use heading-specific tags and exclude
inherited filetags. Applying changes org
source but does not automatically rebuild the derived RAG index.

`pkms rag serve` starts a foreground local HTTP server with the browser UI and
HTTP API:

- `GET /health` returns service liveness.
- `GET /status` returns SQLite index counts and embedding model names.
- `GET /index/status` returns background index progress.
- `POST /index/start` starts a background rebuild from the server's startup
  source.
- `POST /ingest` accepts `application/x-ndjson`.
- `POST /search` accepts `{"query":"...","limit":10}`.
- `POST /retrieve` accepts `{"query":"...","limit":10,"mode":"hybrid"}`.

On startup, `pkms rag serve` starts a rebuild from the selected project or the
retrieval NDJSON passed with `--index-source`.
With the `web` feature and a loopback bind, project result titles open the
cited Org or Markdown section in the shared project viewer.

FastEmbed is the default embedding provider. For deterministic local tests, set
`PKMS_RAG_EMBEDDING_PROVIDER=hash`. To avoid model downloads in restricted
networks, point `[rag].fastembed_model_dir` or
`PKMS_RAG_FASTEMBED_MODEL_DIR` at a local FastEmbed model directory. The
environment variable overrides the config value.

FastEmbed defaults to `auto`, which uses an available OpenVINO GPU and falls
back to CPU. Set `PKMS_RAG_EMBEDDING_DEVICE=cpu` to select CPU or `gpu` to require
GPU inference. Enable `PKMS_LOG=pkms_rag=debug` to see backend selection on
stderr. See [GPU inference](rag.md#gpu-inference) for plugin setup.

## Statistics and Discovery

```bash
pkms stats
pkms stats --days 30
pkms stats --hubs
pkms stats --hubs 20
pkms stats --tags
pkms stats --todos
pkms orphans
pkms orphans --with-dailies
pkms orphans --limit 20
pkms suggest <uuid>
pkms suggest <uuid> --limit 5
pkms suggest <uuid> --all
pkms mentions <target>
pkms mentions <target> --incoming
pkms mentions <target> --with-dailies
cat draft.org | pkms mentions -
```

`stats` accepts only one mode selector per invocation: `--days`, `--hubs`,
`--tags`, or `--todos`. Combining selectors is a CLI error.

`--todos` and heading output use the TODO states configured under `[agenda]`;
other uppercase heading prefixes remain part of the heading title.

`suggest` returns at most ten candidates per target by default. `--limit N`
selects another positive bound; `--all` explicitly returns every candidate.

`mentions` finds unlinked references: phrases that name a note by title or
alias. By default it scans the target note (a heading target scans only its
subtree) or the org text from stdin when the target is `-`, and reports the
notes it names. `--incoming` does the reverse. It scans other notes for the
target's title and aliases. Each record carries `line`, `col` (1-based, in
characters), `phrase`, the mentioned note's `uuid` and `title`, `match`
(`title` or `alias`), `already_linked`, and the `source_uuid`, `source_title`,
and `path` of the scanned note (`null` for stdin). The default mode ignores
names shorter than 3 characters, heading nodes, and daily notes unless
`--with-dailies` is set.

## Creation and Repair

```bash
pkms new "My Note"
pkms new "My Note" --create
pkms new "My Note" --create --tags "tag1,tag2"
pkms new "My Note" --create --aliases "Alias1,Alias2"
pkms new "My Note" --create --body draft.org
cat draft.org | pkms new "My Note" --create --body -
pkms new "Existing Note" --create --heading "Heading"
pkms new "Field Guide" --format markdown --create
pkms new roam/field_guide.md --heading "Setup" --create
pkms extract <heading-uuid>
pkms extract <heading-uuid> "New Note Title" --apply
pkms fix uuid <broken-uuid> <replacement-uuid>
pkms fix uuid <broken-uuid> <replacement-uuid> --apply
pkms fix attach
pkms fix attach --apply
pkms fix attach --apply --copy
pkms fix link "docs/old.md#setup" "docs/guide.md#install"
pkms fix link "docs/old.md#setup" "docs/guide.md#install" --apply
pkms extract "docs/guide.md#setup" "Setup Guide"
pkms extract "docs/guide.md#setup" "Setup Guide" --apply
```

For a Markdown section, use the project-relative path and its anchor. Preview
lists the source, destination, files to update, and required edits in linked
projects. Apply moves the section, rebases its file links, and updates inbound
references in the owning project. The command stops before writing if a linked
project needs an edit or the destination already exists.


`fix link` previews destination edits in the owning project. It accepts a
project-relative file path with an optional heading fragment. The replacement
file and section must exist. With `--apply`, PKMS rechecks source contents
before changing the declared destinations, including Markdown reference
definitions. Files in linked projects are outside the write scope.


For Markdown, `--format markdown` creates a document with a top-level title
and a title-derived filename. When `--heading` selects an existing Markdown
document, PKMS appends a second-level heading and returns its anchor and line.
Markdown creation accepts `--body` and uses the owning project's notes directory.

`new --body <PATH|->` appends native document content from a file or stdin after the
generated header; it requires `--create` and conflicts with `--heading`.

`extract` is a dry run unless `--apply` is present. It accepts a heading-level
UUID, creates a new note whose primary `:ID:` is that heading UUID, and replaces
the old subtree with an `id:` link heading. The optional new title changes only
the new note `#+title`; the replacement link label uses the original heading
title.

`fix uuid` replaces broken `id:` link UUIDs and is a dry run unless `--apply`
is present. `fix attach` repairs missing heading-scoped `attachment:` targets by
finding exactly one matching file under supported `.attach` roots and moving it
to the org-attach path expected for that heading. It also dry-runs by default;
pass `--copy` with `--apply` to copy instead of move.

## Suggestions

```bash
pkms suggest <uuid>
pkms suggest <uuid> --limit 5
pkms suggest <uuid> --exclude-orphans
```

## Tasks

Task commands use the selected project.

```bash
pkms task list
pkms task agenda
pkms task agenda today
pkms task agenda overdue
pkms task agenda upcoming
pkms task agenda upcoming --days 7
pkms task calendar
pkms task calendar --months 3
pkms task calendar -m -1
pkms task list --group state
pkms task list --from-stdin
pkms task list state:TODO tags:work,!blocked
pkms task list date:yest,-sun
pkms task list after:tom before:"2026-06-19 12:00"
pkms task list --columns +Project
pkms task agenda week type:SCHED project:Alpha
pkms task <id> show
pkms task <id> open
pkms task <id> state WAITING
pkms task <id> done
pkms task inbox
pkms task add "Capture local task"
pkms task add title:"Call Alice" sch:mon dead:to tag:phone prio:B
pkms task add note:"Project Alpha" title:"Follow up"
pkms task add dep:2 title:"Follow up on parent task"
pkms task <id> mod sch:2026-05-24
pkms task <id> mod dep:<parent-id>
pkms task <id> postpone
pkms task <id> postpone --to 2026-06-01
```

On ANSI-capable terminals, task text output renders inline `=code=`,
`~orange code~`, and mentions such as `@alice`. Piped text output keeps the
stored strings unchanged unless ANSI output is forced. Changed-task detail text
output starts with `Task: <task title>` before the change lines.
If a successful task mutation changes the canonical task ID assignment, pkms
prints a colored `WARN: Task IDs changed` line to stderr after the command
output. JSON/NDJSON stdout is unchanged and remains parseable.

See [TODO and Agenda](todo-agenda.md) for the full task guide, including task
IDs, filters, table columns, editor behavior, project selection,
state changes, and show output parent/child chains.

`pkms task inbox` and default `pkms task add` use the PKMS inbox note configured
as `[tasks].inbox`. The value can be a note title, UUID, absolute path, or path
relative to `db_root`. Set it to `daily` to use today's daily note and place
new tasks under `* Inbox`. New daily notes are created under `daily_notes_dir`,
or `new_notes_dir` when `daily_notes_dir` is unset.
Use `dep:<task-id>` or `depend:<task-id>` to add a PKMS task as the final child
heading of an existing PKMS task subtree.

Task schedule and deadline dates accept unambiguous prefixes of `today`,
`tomorrow`, or weekday names; weekdays resolve to the next upcoming matching
weekday. They also accept `YYYY-MM-DD`, `YYYY-MM-DD HH:MM`, or `HH:MM`; a time
without a date uses today.

## Configuration

```bash
pkms info
pkms init-config
pkms init-config --project ~/Documents/org
```
