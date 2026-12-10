# Documentation Index

Use this page as the entry point after the root `README.md` or `AGENTS.md`.
The root files stay compact; detailed user, agent, and crate documentation
lives here under `docs/`.

## User Guides

- [Project documentation](project.md): headless link checks, search, backlinks, and project RAG.
- [Installation](installation.md): install from source and build optional
  feature sets.
- [Configuration](configuration.md): database root resolution, note
  directories, task settings, RAG, and diagnostics.
- [Linked workspaces](configuration.md#linked-workspaces): connect the
  personal Org database and project documentation with directional links.
- [Notes Database Format](database-format.md): org-roam note shape, IDs, links,
  filetags, heading nodes, and task headings.
- [Command Reference](commands.md): grouped CLI commands and flags. Run
  `pkms <command> --help` for the authoritative parser view.
- [Note Database Commands](note-database-commands.md): practical scenarios for
  health checks, lookup, search, graph navigation, note creation, extraction,
  repair, and pipelines.
- [TODO and Agenda](todo-agenda.md): local task list, agenda, filters, columns,
  IDs, and mutations.
- [Web Viewer](web.md): how to build and run `pkms serve` for notes or
  [project documentation](web.md#browse-a-project).
- [RAG Retrieval](rag.md): how to build, index, retrieve, and serve local
  retrieval over notes.
- [Maintenance Workflows](workflows.md): repeatable note maintenance and task
  workflows.
- [Pipelining](pipelining.md): NDJSON producer and consumer recipes.
- [JSON and NDJSON Output](json-output.md): structured output contracts.

## Architecture and Agent Guides

- [Scenario Guide](scenarios.md): choose a command family by workflow.
- [pkms-manager](../skills/pkms-manager/SKILL.md) maps agent workflows to command references.
- [Architecture](architecture.md): workspace boundaries, command flow, data
  flow, and feature flags.
- [Development](development.md): local development loop, checks, project
  structure, command conventions, and release workflow.
- [Task System Design](task-system.md): implementation rules for task IDs,
  source semantics, filters, and mutations.

## Crate Documentation

- [pkms](crates/pkms.md): umbrella binary crate for CLI parsing, config,
  dispatch, output, and cross-domain command orchestration.
- [pkms-org](crates/pkms-org.md): org discovery, parsing, graph, snapshots, and
  edit primitives.
- [pkms-md](crates/pkms-md.md) covers Markdown parsing and source positions.
- [pkms-db](crates/pkms-db.md): note database command logic and link checks.
- [pkms-task](crates/pkms-task.md): local task domain model, IDs, filters,
  providers, and mutations.
- [pkms-rag](crates/pkms-rag.md): local retrieval models, SQLite index,
  embeddings, search, retrieval, and RAG HTTP API.
- [pkms-web](crates/pkms-web.md): local note viewer, HTML rendering, assets, and
  foreground HTTP serving.
- [pkms-tokens](crates/pkms-tokens.md): token encoding, counting, and
  truncation leaf utilities.

## Where To Start

| Work | Start here | Then open |
|------|------------|-----------|
| Use `pkms` on notes | [Command Reference](commands.md) | [Note Database Commands](note-database-commands.md) |
| Work with tasks | [TODO and Agenda](todo-agenda.md) | [Task System Design](task-system.md) for implementation |
| Run local retrieval | [RAG Retrieval](rag.md) | [pkms-rag crate](crates/pkms-rag.md) |
| Run the web viewer | [Web Viewer](web.md) | [pkms-web crate](crates/pkms-web.md) |
| Browse project documentation | [Browse a project](web.md#browse-a-project) | [Add a project relation index](web.md#add-a-project-relation-index) |
| Search or check project documentation | [Project documentation](project.md) | [Linked workspaces](configuration.md#linked-workspaces) for multiple sources |
| Change command behavior | [Development](development.md) | [pkms crate](crates/pkms.md) and the domain crate |
| Change parsing or graph logic | [pkms-org crate](crates/pkms-org.md) | [Notes Database Format](database-format.md) |
| Change database checks | [pkms-db crate](crates/pkms-db.md) | [Note Database Commands](note-database-commands.md) |
| Change tasks | [pkms-task crate](crates/pkms-task.md) | [Task System Design](task-system.md) |
