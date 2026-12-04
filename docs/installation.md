# Installation

## Cargo

Install from a local checkout:

```bash
cargo install --path crates/pkms
```

The repository root is a virtual Cargo workspace, so installation must target
the umbrella binary package rather than `.`. Workspace-level `cargo run`
commands work because `crates/pkms` is the default member.

Build with the local web viewer and project commands:

```bash
cargo install --path crates/pkms --features web
```

Build with SSH-backed remote file-link checks:

```bash
cargo install --path crates/pkms --features ssh
```

Build with local RAG retrieval:

```bash
cargo install --path crates/pkms --features rag
```

Features can be combined when needed:

```bash
cargo install --path crates/pkms --features web,ssh,rag
```

Run directly from the checkout:

```bash
cargo run -- <args>
```

## Web Feature

The `web` feature enables `serve`, the headless `project` commands, and
project sources in linked workspaces. The viewer renders Org and Markdown.
It uses KaTeX for formulas and Syntect for source block highlighting.

## SSH Feature

The `ssh` feature enables explicit remote `file:` link checks for TRAMP-style
SSH targets such as `/ssh:host:/absolute/path`. Default builds keep
`--remote-file-links` visible but reject it with setup guidance.

## RAG Feature

The `rag` feature enables `pkms rag` and the optional `pkms-rag` dependency.
Combine `web,rag` for `pkms project index`, `status`, and `retrieve`, or to
retrieve from project sources in a linked workspace.
The RAG crate uses FastEmbed by default, so first indexing or dense retrieval
may download model files. Use `PKMS_RAG_EMBEDDING_PROVIDER=hash` for
deterministic local runs that avoid FastEmbed model setup. In restricted
networks, set `PKMS_RAG_FASTEMBED_MODEL_DIR` to load a locally downloaded model
directory without using the FastEmbed download path, or configure the same path
persistently with `[rag].fastembed_model_dir`.

The standard RAG build supports CPU inference. On Intel GPUs, install a
compatible driver and OpenVINO execution-provider plugin to enable automatic
GPU selection. See [GPU inference](rag.md#gpu-inference) for plugin discovery
and CPU fallback.
