# JSON and NDJSON Output

## Project navigation output

For single or linked project lookups, each navigable record carries `ref`, `source`,
`path`, `title`, and a one-based `line`. Org records also carry `uuid` where
available. Use `ref` and `line` together to identify a passage. Keep the
same workspace on both sides of a pipeline. The project's `get`,
`open`, `validate`, and `suggest` commands accept these NDJSON records.
A file reference can include a heading fragment, as in
`scenario:docs/guide.md#quick-start`. When given this target, `get` returns the
heading block and `open` starts the editor at the heading. Both return the
fragment in `ref`. A record with just an Org `uuid` resolves in the home source.

Links return a declaring location and a destination, or an issue when the
destination is unavailable. Citation and bibliography links also carry
visible evidence locations when supplied. Validation and check results
report a `healthy` flag and an `issues` array with source-qualified locations.
Workspace RAG adds `ref`, `source`, and `line` to passage records and
reports per-source index status in the JSON envelope.

The [workspace schema](../skills/pkms-manager/schemas/workspace.json) describes
these shared records and the workspace information and validation envelopes.

Most commands accept structured output flags:

```bash
pkms --output-format json check
pkms --output-format json query "rust"
pkms --output-format json stats
pkms --output-format ndjson resolve --title "graph"
```

Use JSON when one command result should be consumed as a whole. Use NDJSON when
passing a stream of note, task, or RAG chunk records to another command.

`pkms rag index` is a text-only exception: it prints rebuild progress to stderr,
prints its final summary to stdout, and rejects `--output-format`.

NDJSON is stream-oriented only for commands that produce multiple records, such
as the producers listed in [Pipelining](pipelining.md). Commands that are not
stream producers print one compact JSON object on one line when the selected
format is `ndjson`; prefer `json` for those commands when pretty output is more
useful.

## Example JSON

```json
{
  "uuid": "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa",
  "title": "Example Note",
  "path": "/home/user/Documents/org/roam/example.org"
}
```

## Example NDJSON

```json
{"uuid":"aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa","title":"Example Note"}
{"uuid":"bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb","title":"Related Note"}
```

NDJSON is one JSON object per line. Pipeline consumers read the `uuid` field by
default unless the command documents a narrower input shape.

`query` bounds each result's `content_matches` to three entries by default and
includes `content_matches_total` so consumers can detect truncation. Use
`--max-matches-per-note N` or `--all-matches` to select another policy.

`rag status` returns the `status` definition in
`skills/pkms-manager/schemas/workspace.json` by default. Each source reports
index freshness and `last_indexed_at` as Unix seconds or `null`.
With `--rag-db`, status describes the selected index directly and matches
`skills/pkms-manager/schemas/rag-status.json`.

## Check output

`check` and `validate` return source-qualified records in `issues`. A local
link finding has a kind such as `file_link`, `id_link`, or `attachment_link`.
Explicit SSH link checks use `remote_file_link`, with `backend` and
`error_kind` describing the outcome. Missing targets use `not_found`.

```json
{
  "ref": "notes:example.org",
  "source": "notes",
  "path": "/home/user/notes/example.org",
  "line": 7,
  "title": "Example Note",
  "kind": "remote_file_link",
  "target": "/ssh:example.org:/srv/doc.org",
  "backend": "ssh",
  "error_kind": "hostkey",
  "message": "Host key verification failed"
}
```
