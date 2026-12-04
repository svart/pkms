use super::*;
#[cfg(feature = "web")]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(feature = "web")]
use std::net::TcpStream;
#[cfg(feature = "web")]
use std::process::{Command, Stdio};

#[test]
fn test_rag_help_works() {
    let (stdout, stderr, status) = run(&["rag", "--help"]);

    assert!(
        status.success(),
        "rag help should succeed\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("status"));
    assert!(stdout.contains("retrieve"));
    assert!(!stdout.contains("tags"));
    assert!(stdout.contains("serve"));
}

#[test]
fn test_rag_index_rejects_unknown_embedding_device() {
    let db = TestDb::clean();
    let config_home = setup_test_config_home();
    let output = std::process::Command::new(pkms_binary())
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PKMS_RAG_EMBEDDING_DEVICE", "invalid-device")
        .env("PKMS_RAG_EMBEDDING_PROVIDER", "fastembed")
        .env(
            "PKMS_RAG_FASTEMBED_MODEL_DIR",
            db.root().join("missing-model"),
        )
        .args(["rag", "index", "--project"])
        .arg(db.root())
        .arg("--rag-db")
        .arg(db.root().join("rag.sqlite3"))
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("expected auto, cpu, or gpu"), "{stderr}");
}

#[test]
fn test_rag_index_reports_required_gpu_failure() {
    let db = TestDb::clean();
    let config_home = setup_test_config_home();
    let mut command = std::process::Command::new(pkms_binary());
    configure_test_command(&mut command, config_home.path());
    let output = command
        .env("PKMS_RAG_EMBEDDING_DEVICE", "gpu")
        .env("PKMS_RAG_EMBEDDING_PROVIDER", "fastembed")
        .env("PKMS_RAG_OPENVINO_PLUGIN", db.root().join("missing-plugin"))
        .args(["rag", "index", "--project"])
        .arg(db.root())
        .arg("--rag-db")
        .arg(db.root().join("rag.sqlite3"))
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("GPU embedding requested"), "{stderr}");
    assert!(
        stderr.contains("failed to load OpenVINO plugin"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("selected RAG embedding backend"),
        "{stderr}"
    );
}

#[test]
fn test_rag_search_and_retrieve_apply_shared_scope_filters() {
    let db = TestDb::clean();
    for (path, id, tags) in [
        (
            "projects/keep.org",
            "81818181-8181-4181-8181-818181818181",
            ":keep:",
        ),
        (
            "projects/2026-08-27.org",
            "82828282-8282-4282-8282-828282828282",
            ":keep:",
        ),
        (
            "archive/other.org",
            "83838383-8383-4383-8383-838383838383",
            ":keep:",
        ),
    ] {
        db.write_roam(
            path,
            &format!(
                ":PROPERTIES:\n:ID:       {id}\n:END:\n#+title: Scoped Retrieval {path}\n#+filetags: {tags}\n\nscopedneedle retrieval body\n"
            ),
        );
    }
    let rag_db = db.root().join("rag.sqlite3");
    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "index failed: {stderr}");

    for command in ["search", "retrieve"] {
        let (value, status) = run_hash_json(&[
            "--project",
            db.root().to_str().unwrap(),
            "--output-format",
            "json",
            "rag",
            command,
            "scopedneedle",
            "--rag-db",
            rag_db.to_str().unwrap(),
            "--include-tags",
            "keep",
            "--path-prefix",
            "roam/projects",
            "--without-dailies",
        ]);
        assert!(status.success(), "{command} failed: {value}");
        assert_eq!(value["results"].as_array().unwrap().len(), 1);
        let result = &value["results"][0];
        let path = result
            .get("path")
            .or_else(|| result.get("result").and_then(|item| item.get("path")))
            .and_then(serde_json::Value::as_str)
            .unwrap();
        assert_eq!(path, "roam/projects/keep.org");
    }
}

#[test]
fn test_tag_suggestions_apply_shared_scope_filters() {
    let db = TestDb::clean();
    db.write_roam(
        "target.org",
        ":PROPERTIES:\n:ID:       91919191-9191-4191-8191-919191919191\n:END:\n#+title: Scope Target\n\nsemantic scope workflow\n",
    );
    db.write_roam(
        "regular.org",
        ":PROPERTIES:\n:ID:       92929292-9292-4292-8292-929292929292\n:END:\n#+title: Regular Neighbor\n#+filetags: :regular-source:\n\nsemantic scope workflow\n",
    );
    db.write_roam(
        "2026-08-27.org",
        ":PROPERTIES:\n:ID:       93939393-9393-4393-8393-939393939393\n:END:\n#+title: Daily Neighbor\n#+filetags: :daily-source:\n\nsemantic scope workflow\n",
    );
    let rag_db = db.root().join("rag.sqlite3");
    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "index failed: {stderr}");

    let (value, status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "tags",
        "suggest",
        "91919191-9191-4191-8191-919191919191",
        "--rag-db",
        rag_db.to_str().unwrap(),
        "--without-dailies",
    ]);
    assert!(status.success());
    let tags = value["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["tag"].as_str())
        .collect::<Vec<_>>();
    assert!(
        tags.contains(&"regular-source"),
        "unexpected suggestions: {value}"
    );
    assert!(
        !tags.contains(&"daily-source"),
        "unexpected suggestions: {value}"
    );
}

#[test]
fn test_rag_status_json_empty_index() {
    let db = TestDb::clean();
    let rag_db = db.root().join("rag.sqlite3");
    let (value, status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "status",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);

    assert!(status.success());
    assert_eq!(value["notes"], 0);
    assert_eq!(value["chunks"], 0);
    assert_eq!(value["db_path"], rag_db.to_string_lossy().as_ref());
    assert!(value["last_indexed_at"].is_null());
    assert_eq!(value["source"]["discovered_files"], 0);
    assert_eq!(value["index_exists"], false);
    assert!(!rag_db.exists());
}

#[test]
fn test_rag_status_reports_source_index_completeness() {
    let db = TestDb::clean();
    db.write_roam(
        "indexed.org",
        ":PROPERTIES:\n:ID:       24242424-2424-4424-8424-242424242424\n:END:\n#+title: Indexed\n\nRetrievable body.\n",
    );
    db.write_roam(
        "empty.org",
        ":PROPERTIES:\n:ID:       25252525-2525-4525-8525-252525252525\n:END:\n#+title: Empty\n",
    );
    db.write_roam("excluded.org", "#+title: Missing note ID\n\nBody.\n");
    let rag_db = db.root().join("rag.sqlite3");
    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "index failed: {stderr}");

    let (indexed, status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "status",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success());
    let last_indexed_at = indexed["last_indexed_at"].as_i64().unwrap();
    let indexed_at = chrono::DateTime::from_timestamp(last_indexed_at, 0).unwrap();
    let (stdout, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "text",
        "rag",
        "status",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "status failed: {stderr}");
    let expected = format!("Last indexed at: {}", indexed_at.format("%F %T UTC"));
    assert!(stdout.lines().any(|line| line == expected), "{stdout}");
    assert_eq!(indexed["source"]["discovered_files"], 3);
    assert_eq!(indexed["source"]["indexable_notes"], 3);
    assert_eq!(indexed["source"]["indexed_notes"], 3);
    assert_eq!(indexed["source"]["empty_notes"], 1);
    assert_eq!(indexed["source"]["excluded_files"], 0);
    assert_eq!(indexed["source"]["missing_notes"], 0);
    assert_eq!(indexed["source"]["orphaned_index_notes"], 0);

    std::fs::remove_file(db.root().join("roam/indexed.org")).unwrap();
    db.write_roam(
        "missing.org",
        ":PROPERTIES:\n:ID:       26262626-2626-4626-8626-262626262626\n:END:\n#+title: Missing From Index\n\nNew body.\n",
    );
    let (drifted, status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "status",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success());
    assert_eq!(drifted["source"]["discovered_files"], 3);
    assert_eq!(drifted["source"]["indexable_notes"], 3);
    assert_eq!(drifted["source"]["indexed_notes"], 2);
    assert_eq!(drifted["source"]["missing_notes"], 1);
    assert_eq!(drifted["source"]["orphaned_index_notes"], 1);
}

#[test]
fn test_rag_status_reports_notes_changed_since_index() {
    let db = TestDb::clean();
    db.write_roam(
        "edited.org",
        ":PROPERTIES:\n:ID:       2a2a2a2a-2a2a-4a2a-8a2a-2a2a2a2a2a2a\n:END:\n#+title: Edited\n\nOriginal body.\n",
    );
    db.write_roam(
        "untouched.org",
        ":PROPERTIES:\n:ID:       2b2b2b2b-2b2b-4b2b-8b2b-2b2b2b2b2b2b\n:END:\n#+title: Untouched\n\nStable body.\n",
    );
    let rag_db = db.root().join("rag.sqlite3");
    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "index failed: {stderr}");
    let status_args = [
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "status",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ];

    let (fresh, status) = run_hash_json(&status_args);
    assert!(status.success());
    assert_eq!(fresh["source"]["changed_notes"], 0);

    db.write_roam(
        "edited.org",
        ":PROPERTIES:\n:ID:       2a2a2a2a-2a2a-4a2a-8a2a-2a2a2a2a2a2a\n:END:\n#+title: Edited\n\nOriginal body.\n\nA paragraph added after indexing.\n",
    );
    let (edited, status) = run_hash_json(&status_args);
    assert!(status.success());
    assert_eq!(edited["source"]["indexed_notes"], 2);
    assert_eq!(edited["source"]["missing_notes"], 0);
    assert_eq!(edited["source"]["changed_notes"], 1);
}

#[test]
fn test_rag_project_reads_drop_stale_markdown_and_keep_current_passages() {
    let db = TestDb::clean();
    let rag_db = db.root().join("rag.sqlite3");
    let run = |subcommand: &str, extra: &[&str]| {
        let mut args = vec![
            "--project",
            db.root().to_str().unwrap(),
            "rag",
            subcommand,
            "--rag-db",
            rag_db.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        run_hash(&args)
    };
    db.write_roam("stable.md", "# Stable\n\nLingonberry telemetry.\n");
    db.write_roam("edited.md", "# Edited\n\nLingonberry workflow.\n");
    db.write_roam("deleted.md", "# Deleted\n\nLingonberry logs.\n");
    let (_, stderr, status) = run("index", &[]);
    assert!(status.success(), "{stderr}");

    db.write_roam("edited.md", "# Edited\n\nJuniper workflow.\n");
    std::fs::remove_file(db.root().join("roam/deleted.md")).unwrap();
    for (command, extra) in [
        ("search", vec!["Lingonberry", "--output-format", "json"]),
        (
            "retrieve",
            vec!["Lingonberry", "--output-format", "json", "--mode", "hybrid"],
        ),
    ] {
        let (stdout, stderr, status) = run(command, &extra);
        assert!(status.success(), "{stderr}");
        let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let results = json["results"].as_array().unwrap();
        assert_eq!(results.len(), 1, "{json}");
        assert_eq!(results[0]["path"], "roam/stable.md");
        assert!(results[0].get("uuid").is_none());
    }

    let (_, stderr, status) = run("index", &["--force-rebuild"]);
    assert!(status.success(), "{stderr}");
    let (stdout, stderr, status) = run("search", &["Juniper", "--output-format", "json"]);
    assert!(status.success(), "{stderr}");
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(json["results"][0]["path"], "roam/edited.md");
}

#[test]
fn test_rag_index_and_status_share_configured_ignore_patterns() {
    let db = TestDb::clean();
    db.write_roam(
        "keep.org",
        ":PROPERTIES:\n:ID:       27272727-2727-4727-8727-272727272727\n:END:\n#+title: Keep\n\nkeepneedle\n",
    );
    db.write_roam(
        "ignored/skip.org",
        ":PROPERTIES:\n:ID:       28282828-2828-4828-8828-282828282828\n:END:\n#+title: Skip\n\nskipneedle\n",
    );
    std::fs::write(
        db.root().join(".pkms.toml"),
        "ignore_patterns = ['ignored']\n[rag]\nindex_dir = 'local/cache'\n",
    )
    .unwrap();
    let config = format!("default_project = '{}'\n{TEST_CONFIG}", db.root().display());

    let (_, stderr, status) = run_hash_with_config(&["rag", "index"], &config);
    assert!(status.success(), "index failed: {stderr}");
    let (value, status) =
        run_hash_json_with_config(&["--output-format", "json", "rag", "status"], &config);
    assert!(status.success());
    let source = &value["sources"][0];
    assert_eq!(source["indexed_notes"], 1);
    assert_eq!(source["missing_notes"], 0);
    assert_eq!(source["outside_scope_notes"], 0);
}

#[test]
fn test_rag_ingest_search_and_retrieve_json() {
    let db = TestDb::clean();
    let rag_db = db.root().join("rag.sqlite3");
    let fixture = rag_fixture();

    let (ingest, ingest_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "ingest",
        fixture.to_str().unwrap(),
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(ingest_status.success());
    assert_eq!(ingest["chunks_upserted"], 2);
    assert_eq!(ingest["embeddings_computed"], 2);

    let (search, search_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "search",
        "externalHostname",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(search_status.success());
    assert_eq!(search["query"], "externalHostname");
    assert_eq!(
        search["results"][0]["title"],
        "Media Library Migration to Jellyfin"
    );
    assert_eq!(
        search["results"][0]["uuid"],
        "c6404b7e-5194-4a5a-89b6-cc9d4ae7ee27"
    );
    assert!(search["results"][0].get("note_id").is_none());

    let (retrieve, retrieve_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "retrieve",
        "agenda inspect tasks",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(retrieve_status.success());
    assert_eq!(retrieve["query"], "agenda inspect tasks");
    assert_eq!(retrieve["results"][0]["title"], "PKMS Task Backend");
    assert_eq!(
        retrieve["results"][0]["uuid"],
        "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa"
    );
    assert!(retrieve["results"][0].get("note_id").is_none());
}

#[test]
fn test_rag_retrieve_text_uses_readable_chunk_layout() {
    let db = TestDb::clean();
    let rag_db = db.root().join("rag.sqlite3");
    let fixture = rag_fixture();

    let (_, ingest_stderr, ingest_status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "ingest",
        fixture.to_str().unwrap(),
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(ingest_status.success(), "ingest failed: {ingest_stderr}");

    let (stdout, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "retrieve",
        "agenda jellyfin",
        "--limit",
        "2",
        "--mode",
        "bm25",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);

    assert!(
        status.success(),
        "retrieve failed\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        stdout,
        "\
[ops/media-library.org:40-58] score 0.585 (bm25+metadata+links)
Media Library Migration to Jellyfin
Jellyfin internal host stays jellyfin:8096/jellyfin, but jellyfin.externalHostname must be http://media.example.com/jellyfin so browser Play on Jellyfin links are reachable.

[tasks/pkms-task.org:10-16] score 0.452 (bm25+metadata+links)
PKMS Task Backend
Use pkms task agenda week --output-format json to inspect the week's local tasks without mutating them.
",
        "stdout used an unexpected chunk layout"
    );
}

#[test]
fn test_tags_suggest_note_previews_then_adds_filetags() {
    let db = TestDb::clean();
    db.write_roam(
        "target-note.org",
        r#":PROPERTIES:
:ID:       11111111-1111-4111-8111-111111111111
:END:
#+title: Target Note

* Retrieval
Semantic retrieval workflow for local notes.
"#,
    );
    let target_path = db.root().join("roam/target-note.org");
    db.write_roam(
        "neighbor-note.org",
        r#":PROPERTIES:
:ID:       22222222-2222-4222-8222-222222222222
:END:
#+title: Neighbor Note
#+filetags: :rag:

* Retrieval
Semantic retrieval workflow for local notes.
"#,
    );
    let rag_db = db.root().join("rag.sqlite3");
    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "index failed: {stderr}");

    let before = std::fs::read_to_string(&target_path).unwrap();
    let (preview, preview_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "tags",
        "suggest",
        "11111111-1111-4111-8111-111111111111",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(preview_status.success());
    assert_eq!(preview["target"]["kind"], "note");
    assert_eq!(preview["suggestions"][0]["tag"], "rag");
    assert_eq!(preview["applied"], false);
    assert_eq!(std::fs::read_to_string(&target_path).unwrap(), before);

    let ndjson_args = [
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "ndjson",
        "tags",
        "suggest",
        "11111111-1111-4111-8111-111111111111",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ];
    let (stdout, stderr, ndjson_status) = run_hash(&ndjson_args);
    assert!(
        ndjson_status.success(),
        "NDJSON failed:\n{stdout}\n{stderr}"
    );
    let records = assert_ndjson_output(&ndjson_args, &stdout);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["suggestion"]["tag"], "rag");
    assert!(records[0].get("suggestions").is_none());

    let (applied, apply_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "tags",
        "suggest",
        "11111111-1111-4111-8111-111111111111",
        "--rag-db",
        rag_db.to_str().unwrap(),
        "--apply",
    ]);
    assert!(apply_status.success());
    assert_eq!(applied["applied"], true);
    let content = std::fs::read_to_string(&target_path).unwrap();
    assert!(content.contains("#+title: Target Note\n#+filetags: :rag:\n"));
}

#[test]
fn test_tags_suggest_task_recommends_only_heading_tags_and_applies_additively() {
    let db = TestDb::clean();
    db.write_roam(
        "a-target-task.org",
        r#":PROPERTIES:
:ID:       33333333-3333-4333-8333-333333333333
:END:
#+title: Target Tasks
#+filetags: :agenda:

* TODO Call supplier about semantic retrieval :existing:
Discuss the local retrieval workflow.
"#,
    );
    let target_path = db.root().join("roam/a-target-task.org");
    db.write_roam(
        "b-neighbor-task.org",
        r#":PROPERTIES:
:ID:       44444444-4444-4444-8444-444444444444
:END:
#+title: Neighbor Tasks
#+filetags: :work:

* TODO Call supplier about semantic retrieval :phone:
Discuss the local retrieval workflow.
"#,
    );
    let rag_db = db.root().join("rag.sqlite3");
    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(status.success(), "index failed: {stderr}");

    let (output, tag_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "tags",
        "suggest",
        "1",
        "--rag-db",
        rag_db.to_str().unwrap(),
        "--apply",
    ]);
    assert!(tag_status.success());
    assert_eq!(output["target"]["kind"], "task");
    assert_eq!(output["suggestions"][0]["tag"], "phone");
    assert!(
        output["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["tag"] != "work")
    );
    assert_eq!(output["applied"], true);
    let content = std::fs::read_to_string(&target_path).unwrap();
    assert!(content.contains(":existing:phone:"));
    assert!(content.contains("#+filetags: :agenda:"));
}

#[test]
fn test_tags_suggest_reports_empty_index_and_rejects_ambiguous_targets() {
    let db = TestDb::clean();
    db.write_roam(
        "target.org",
        r#":PROPERTIES:
:ID:       55555555-5555-4555-8555-555555555555
:END:
#+title: Target

Body.
"#,
    );
    let rag_db = db.root().join("empty.sqlite3");
    let (stdout, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "tags",
        "suggest",
        "55555555-5555-4555-8555-555555555555",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(!status.success());
    assert!(stdout.is_empty());
    assert!(stderr.contains("run `pkms rag index` first"));

    let (_, stderr, status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "tags",
        "suggest",
        "remote:123",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(!status.success());
    assert!(stderr.contains("full note UUID or canonical task ID"));
}

#[test]
fn test_rag_index_uses_db_root_as_notes_root_fallback() {
    let db = TestDb::clean();
    db.write_roam(
        "api-semantic-search.org",
        r#":PROPERTIES:
:ID:       eeeeeeee-eeee-4eee-eeee-eeeeeeeeeeee
:END:
#+title: API Semantic Search
* API usage
Agents call retrieve to search mounted PKMS notes.
"#,
    );
    let rag_db = db.root().join("rag.sqlite3");

    let (index_stdout, index_stderr, index_status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(
        index_status.success(),
        "index failed\nstdout: {index_stdout}\nstderr: {index_stderr}"
    );
    assert!(index_stdout.contains("Index phase: complete"));
    assert!(index_stdout.contains("Chunks: 1 seen"));

    let (search, search_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "search",
        "mounted PKMS",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(search_status.success());
    assert_eq!(
        search["results"][0]["uuid"],
        "eeeeeeee-eeee-4eee-eeee-eeeeeeeeeeee"
    );
    assert!(search["results"][0].get("note_id").is_none());
}

#[test]
fn test_rag_search_ndjson_pipes_to_task_list() {
    let db = TestDb::clean();
    db.write_roam(
        "distributed-mesh.org",
        r#":PROPERTIES:
:ID:       dddddddd-dddd-4ddd-dddd-dddddddddddd
:END:
#+title: Distributed Mesh Project
* Context
Distributed mesh planning and execution notes.
* TODO Ship mesh routing milestone
"#,
    );
    let rag_db = db.root().join("rag.sqlite3");

    let (index_stdout, index_stderr, index_status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(
        index_status.success(),
        "index failed\nstdout: {index_stdout}\nstderr: {index_stderr}"
    );

    let (task_stdout, task_stderr, task_status) = run_pipe(
        &[
            "--project",
            db.root().to_str().unwrap(),
            "rag",
            "search",
            "distributed mesh",
            "--rag-db",
            rag_db.to_str().unwrap(),
            "--output-format",
            "ndjson",
        ],
        &[
            "--project",
            db.root().to_str().unwrap(),
            "--output-format",
            "json",
            "task",
            "list",
            "--from-stdin",
        ],
    );
    assert!(
        task_status.success(),
        "task list --from-stdin failed:\n{task_stdout}\n{task_stderr}"
    );
    let tasks: serde_json::Value = serde_json::from_str(task_stdout.trim()).unwrap();
    let items = tasks["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["note_uuid"],
        "dddddddd-dddd-4ddd-dddd-dddddddddddd"
    );
    assert_eq!(items[0]["title"], "Ship mesh routing milestone");
}

#[test]
fn test_rag_index_text_reports_progress_on_stderr() {
    let db = TestDb::clean();
    db.write_roam(
        "progress-rag.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Progress RAG Source
* Progress source
The database root feeds the progress-reporting RAG index.
"#,
    );
    let config = format!("default_project = '{}'\n{TEST_CONFIG}", db.root().display());

    let (stdout, stderr, status) = run_hash_with_config(&["rag", "index"], &config);

    assert!(status.success());
    assert!(stdout.contains("Index phase: complete"));
    assert!(
        stderr.contains("RAG index: Processing records"),
        "stderr should include record progress\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("RAG index: Embedding chunks"),
        "stderr should include embedding progress\nstderr: {stderr}"
    );
}

#[test]
fn test_rag_index_and_search_use_root_local_index_dir() {
    let db = TestDb::clean();
    db.write_roam(
        "configured-rag.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Configured RAG Source
* Configured source
The configured database root feeds the RAG index.
"#,
    );
    std::fs::write(
        db.root().join(".pkms.toml"),
        "[rag]\nindex_dir = 'local/cache'\n",
    )
    .unwrap();
    let rag_db = db.root().join("local/cache/pkms-rag.sqlite3");
    let config = format!("default_project = '{}'\n{TEST_CONFIG}", db.root().display());

    let (index_stdout, index_stderr, index_status) =
        run_hash_with_config(&["rag", "index"], &config);
    assert!(
        index_status.success(),
        "index failed\nstdout: {index_stdout}\nstderr: {index_stderr}"
    );
    assert!(index_stdout.contains("Index phase: complete"));
    assert!(index_stdout.contains("Chunks: 1 seen"));

    let (search, search_status) = run_hash_json_with_config(
        &[
            "--output-format",
            "json",
            "rag",
            "search",
            "configured database root",
        ],
        &config,
    );
    assert!(search_status.success());
    assert!(rag_db.is_file());
    assert_eq!(
        search["sources"][0]["db_path"],
        rag_db.to_string_lossy().as_ref()
    );
    assert_eq!(
        search["results"][0]["uuid"],
        "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa"
    );
    assert!(search["results"][0].get("note_id").is_none());
}

#[test]
fn test_rag_index_force_rebuild_removes_existing_sqlite_index() {
    let db = TestDb::clean();
    db.write_roam(
        "force-rebuild.org",
        r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
#+title: Force Rebuild Source
* Force rebuild
The RAG force rebuild path starts from an empty SQLite index.
"#,
    );
    let rag_db = db.root().join("rag.sqlite3");

    let (first_stdout, first_stderr, first_status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(
        first_status.success(),
        "first index failed\nstdout: {first_stdout}\nstderr: {first_stderr}"
    );

    let (second_stdout, second_stderr, second_status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(
        second_status.success(),
        "second index failed\nstdout: {second_stdout}\nstderr: {second_stderr}"
    );
    assert!(second_stdout.contains("Chunks: 1 seen, 0 upserted, 1 unchanged, 0 deleted"));
    assert!(second_stdout.contains("Embeddings: 0 computed, 1 skipped"));

    let (force_stdout, force_stderr, force_status) = run_hash(&[
        "--project",
        db.root().to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        rag_db.to_str().unwrap(),
        "--force-rebuild",
    ]);
    assert!(
        force_status.success(),
        "force index failed\nstdout: {force_stdout}\nstderr: {force_stderr}"
    );
    assert!(force_stdout.contains("Chunks: 1 seen, 1 upserted, 0 unchanged, 0 deleted"));
    assert!(force_stdout.contains("Embeddings: 1 computed, 0 skipped"));

    let (search, search_status) = run_hash_json(&[
        "--project",
        db.root().to_str().unwrap(),
        "--output-format",
        "json",
        "rag",
        "search",
        "empty SQLite index",
        "--rag-db",
        rag_db.to_str().unwrap(),
    ]);
    assert!(search_status.success());
    assert_eq!(
        search["results"][0]["uuid"],
        "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb"
    );
    assert!(search["results"][0].get("note_id").is_none());
}

#[cfg(feature = "web")]
#[test]
fn test_rag_serve_note_route_uses_pkms_serve_viewer() {
    let _server_guard = lock_server_test();
    let db = TestDb::clean();
    db.write_roam(
        "rag-viewer.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: RAG Viewer Note

* Viewer section
RAG result titles open the rendered note viewer.
"#,
    );
    let linked = db.root().parent().unwrap().join("evidence");
    std::fs::create_dir(&linked).unwrap();
    std::fs::write(
        db.root().join(".pkms.toml"),
        "[links]\nevidence = '../evidence'\n",
    )
    .unwrap();
    std::fs::write(linked.join("evidence.md"), "# Linked evidence\n").unwrap();
    std::fs::write(
        db.root().join("guide + notes.md"),
        "# Guide\n\n## River route\n\nRedwood citation.\n\n[Evidence](../evidence/evidence.md)\n\n![Plot](plot.png)\n",
    )
    .unwrap();
    std::fs::write(db.root().join("plot.png"), b"declared bytes").unwrap();
    std::fs::write(db.root().join("private.png"), b"private bytes").unwrap();
    let rag_db = db.root().join("rag.sqlite3");
    let config_home = setup_test_config_home();
    let mut child = Command::new(pkms_binary())
        .args([
            "--project",
            db.root().to_str().unwrap(),
            "rag",
            "serve",
            "--rag-db",
            rag_db.to_str().unwrap(),
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
        .env("PKMS_RAG_EMBEDDING_PROVIDER", "hash")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms rag serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let startup_stderr = if line.is_empty() {
        let mut stderr = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        stderr
    } else {
        String::new()
    };
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}; stderr: {startup_stderr}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, _) = rest.split_once('/').unwrap();

    let response = http_get(host_port, "/?id=aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa");
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("<h1>RAG Viewer Note</h1>"));
    assert!(response.contains("data-preview-url=\"/preview\""));
    assert!(response.contains("Open in Emacs"));

    let org_citation = http_get(host_port, "/?path=roam%2Frag-viewer.org&line=7");
    assert!(org_citation.contains("HTTP/1.1 200 OK"));
    assert!(org_citation.contains("data-section=\"h-7\""));
    assert!(org_citation.contains("id=\"h-7\" class=\"project-line-anchor\""));

    let reader = "/?path=guide+%2B+notes.md&line=5";
    let response = http_get(host_port, reader);
    assert!(response.contains("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains("Redwood citation."));
    assert!(response.contains("data-section=\"h-3\""));
    assert!(response.contains("line=5"));
    assert!(response.contains("/?file=evidence%3Aevidence.md"));
    assert!(response.contains("/project-asset?"));
    let origin = format!("http://{host_port}");
    let root_name = db.root().file_name().unwrap().to_str().unwrap();
    let file = format!("{root_name}%3Aguide%20%2B%20notes.md");

    let linked_note = http_get(host_port, "/?file=evidence%3Aevidence.md");
    assert!(linked_note.contains("Linked evidence"));
    let graph = http_get(host_port, "/workspace/sources");
    assert!(graph.contains("\"evidence\""));
    let preview = http_get(host_port, &format!("/preview?file={file}&line=3"));
    assert!(preview.contains("<h1>River route</h1>"));
    let asset = http_get(
        host_port,
        &format!("/project-asset?file={file}&target=plot.png"),
    );
    assert!(asset.contains("declared bytes"));
    let asset = http_get(
        host_port,
        &format!("/project-asset?file={file}&target=private.png"),
    );
    assert!(asset.contains("404 Not Found"));
    assert!(!asset.contains("private bytes"));
    let request = http_request(
        host_port,
        host_port,
        "POST",
        &format!("/open?file={file}"),
        Some("http://untrusted.example"),
    );
    assert!(request.contains("403 Forbidden"));
    let request = http_request(host_port, "untrusted.example", "GET", reader, None);
    assert!(request.contains("403 Forbidden"));

    std::fs::write(db.root().join("guide + notes.md"), "# Updated guide\n").unwrap();
    let refresh = http_request(
        host_port,
        host_port,
        "POST",
        "/workspace/refresh",
        Some(&origin),
    );
    assert!(refresh.contains("Notes refreshed"));
    let response = http_get(host_port, reader);
    assert!(response.contains("Updated guide"));
    child.kill().unwrap();
    let _ = child.wait();
}

fn run_hash_json(args: &[&str]) -> (serde_json::Value, ExitStatus) {
    let (stdout, _stderr, status) = run_hash(args);
    let value = assert_json_output(args, &stdout);
    (value, status)
}

fn run_hash_json_with_config(args: &[&str], config: &str) -> (serde_json::Value, ExitStatus) {
    let (stdout, _stderr, status) = run_hash_with_config(args, config);
    let value = assert_json_output(args, &stdout);
    (value, status)
}

fn run_hash(args: &[&str]) -> (String, String, ExitStatus) {
    let config_home = setup_test_config_home();
    run_hash_with_config_home(args, config_home.path())
}

fn run_hash_with_config(args: &[&str], config: &str) -> (String, String, ExitStatus) {
    let config_home = tempfile::tempdir().unwrap();
    std::fs::write(config_home.path().join("pkms.toml"), config).unwrap();
    run_hash_with_config_home(args, config_home.path())
}

fn run_hash_with_config_home(
    args: &[&str],
    config_home: &std::path::Path,
) -> (String, String, ExitStatus) {
    let mut command = std::process::Command::new(pkms_binary());
    configure_test_command(&mut command, config_home);
    let output = command
        .env_remove("PKMS_RAG_EMBEDDING_MODEL")
        .env("PKMS_RAG_EMBEDDING_PROVIDER", "hash")
        .args(args)
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
        output.status,
    )
}

fn rag_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../pkms-rag/tests/fixtures/retrieval-export.ndjson")
}

#[cfg(feature = "web")]
fn http_get(host_port: &str, path: &str) -> String {
    http_request(host_port, host_port, "GET", path, None)
}

#[cfg(feature = "web")]
fn http_request(addr: &str, host: &str, method: &str, path: &str, origin: Option<&str>) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n"
    )
    .unwrap();
    if let Some(origin) = origin {
        write!(stream, "Origin: {origin}\r\n").unwrap();
    }
    write!(stream, "\r\n").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn rag_index_rebuilds_the_enclosing_project_index() {
    use serde_json::Value;
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["config", "personal/personal-cache", "project/docs/.git"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    fs::write(
        root.join("personal/.pkms.toml"),
        "[rag]\nindex_dir = 'personal-cache'\n",
    )
    .unwrap();
    let personal_index = root.join("personal/personal-cache/pkms-rag.sqlite3");
    fs::write(&personal_index, b"personal index sentinel").unwrap();
    fs::write(
        root.join("config/pkms.toml"),
        format!(
            "default_project = '{}'\n[rag]\nembedding_model = 'invalid-personal-model'\n",
            root.join("personal").display()
        ),
    )
    .unwrap();
    fs::write(
        root.join("project/.pkms.toml"),
        "[rag]\nindex_dir = 'local/cache'\nembedding_provider = 'hash'\nmode = 'bm25'\n",
    )
    .unwrap();
    fs::write(
        root.join("project/docs/note.org"),
        ":PROPERTIES:\n:ID: 8bc91baa-f34a-41f2-b20f-7e16182847cd\n:END:\n#+title: Org note\n#+filetags: :native:\n\nNative redwood evidence.\n",
    )
    .unwrap();
    fs::write(
        root.join("project/docs/guide.md"),
        "# Guide\n\nProject redwood procedure.\n",
    )
    .unwrap();
    let project_index = root.join("project/local/cache/pkms-rag.sqlite3");
    fs::create_dir_all(project_index.parent().unwrap()).unwrap();
    fs::write(&project_index, b"stale project index").unwrap();

    let invoke = |args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        super::configure_test_command(&mut command, &root.join("config"));
        let output = command
            .current_dir(root.join("project/docs"))
            .env_remove("PKMS_RAG_EMBEDDING_PROVIDER")
            .env_remove("PKMS_RAG_EMBEDDING_MODEL")
            .env_remove("PKMS_RAG_FASTEMBED_MODEL_DIR")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };

    let output = invoke(&[
        "rag",
        "index",
        "--force-rebuild",
        "--embedding-max-body-chars",
        "128",
    ]);
    let logs = String::from_utf8_lossy(&output.stderr);
    assert!(logs.contains("Exporting project documents"), "{logs}");
    assert!(logs.contains("Processing "), "{logs}");
    assert_eq!(
        fs::read(&personal_index).unwrap(),
        b"personal index sentinel"
    );
    assert!(
        fs::read(&project_index)
            .unwrap()
            .starts_with(b"SQLite format 3\0")
    );

    let output = invoke(&["rag", "retrieve", "redwood", "--output-format", "json"]);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        result["sources"][0]["db_path"],
        project_index.to_str().unwrap()
    );
    assert_eq!(result["sources"][0]["indexed_notes"], 2);
    let rows = result["results"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row["ref"] == "project:docs/guide.md#guide")
    );
    assert!(
        rows.iter()
            .any(|row| row["ref"] == "project:docs/note.org" && row["tags"][0] == "native")
    );

    fs::remove_file(root.join("project/docs/guide.md")).unwrap();
    invoke(&["rag", "index"]);
    let output = invoke(&["rag", "retrieve", "redwood", "--output-format", "json"]);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["sources"][0]["indexed_notes"], 1);
    assert_eq!(result["sources"][0]["outside_scope_notes"], 0);
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    assert_eq!(result["results"][0]["ref"], "project:docs/note.org");
}
