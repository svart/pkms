use super::pkms_binary;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn run(root: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(pkms_binary())
        .args(["project", "--path"])
        .arg(root)
        .args(["--output-format", "json"])
        .args(args)
        .env("PKMS_RAG_EMBEDDING_PROVIDER", "hash")
        .env("PKMS_RAG_DB", root.join("personal.sqlite3"))
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn project_checks_and_navigates_without_org_ids() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("README.md"),
        "# Guide\n\n[Good](topic.org#known)\n\n[Broken](topic.org#gone)\n\n[Missing](gone.bin)\n",
    )
    .unwrap();
    fs::write(
        root.join("topic.org"),
        "* Known\n:PROPERTIES:\n:CUSTOM_ID: known\n:END:\nA unique control phrase.\n",
    )
    .unwrap();
    fs::write(root.join("article.tex"), "\\cite{sample}\n").unwrap();
    fs::write(
        root.join(".pkms-graph.json"),
        r#"{
        "version":1,"documents":[{"path":"article.tex"}],
        "edges":[{"source":"article.tex","target":"topic.org","kind":"citation",
        "evidence":{"path":"article.tex","line":1,"text":"sample"}}]
    }"#,
    )
    .unwrap();

    let check = run(root, &["check"], 1);
    let diagnostics = check["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics
            .iter()
            .any(|issue| issue["line"] == 5 && issue["reason"] == "section missing")
    );
    assert!(
        diagnostics
            .iter()
            .any(|issue| issue["line"] == 7 && issue["target"] == "gone.bin")
    );
    assert_eq!(
        run(root, &["check", "--path-prefix", "topic.org"], 0)["diagnostics"],
        serde_json::json!([])
    );
    let hits = run(root, &["search", "unique control phrase"], 0);
    assert_eq!(hits[0]["path"], "topic.org");
    assert_eq!(hits[0]["line"], 5);
    assert_eq!(hits[0]["heading"], "Known");
    let backlinks = run(root, &["backlinks", "topic.org"], 0);
    assert_eq!(backlinks[0]["target_line"], 1);
    assert_eq!(backlinks[1]["evidence_path"], "article.tex");
    assert_eq!(backlinks[1]["source_line"], 1);
    assert_eq!(run(root, &["backlinks", "guide"], 0), serde_json::json!([]));
    assert_eq!(run(root, &["links", "Guide"], 0)[0]["target"], "topic.org");
}

#[cfg(feature = "rag")]
#[test]
fn project_index_refreshes_idless_sources_and_keeps_personal_index_separate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("personal.sqlite3"), "personal index sentinel").unwrap();
    fs::write(root.join("guide.md"), "# Guide\n\nRedwood procedure\n").unwrap();
    fs::write(
        root.join("paper.org"),
        "#+title: Paper\n\n[[pdf:paper.pdf::4][PDF p. 4]]\n\nA redwood control.\n",
    )
    .unwrap();

    assert_eq!(run(root, &["status"], 0)["index_exists"], false);
    assert!(!root.join(".data").exists());
    assert_eq!(run(root, &["index"], 0)["notes_seen"], 2);
    let status = run(root, &["status"], 0);
    assert_eq!(status["source"]["indexed_notes"], 2);
    assert_eq!(status["source"]["missing_notes"], 0);
    let hits = run(
        root,
        &[
            "retrieve",
            "redwood",
            "--mode",
            "bm25",
            "--path-prefix",
            "paper.org",
        ],
        0,
    );
    let hit = &hits["results"][0];
    assert_eq!(hit["path"], "paper.org");
    assert_eq!(hit["start_line"], 3);
    assert_eq!(hit["heading_path"][0], "[[pdf:paper.pdf::4][PDF p. 4]]");

    fs::rename(root.join("guide.md"), root.join("renamed.md")).unwrap();
    fs::write(
        root.join("paper.org"),
        "#+title: Paper\n\nA cedar control.\n",
    )
    .unwrap();
    let status = run(root, &["status"], 0);
    assert_eq!(status["source"]["changed_notes"], 1);
    assert_eq!(status["source"]["missing_notes"], 1);
    assert_eq!(status["source"]["orphaned_index_notes"], 1);
    assert_eq!(run(root, &["index"], 0)["notes_deleted"], 1);
    let hits = run(root, &["retrieve", "redwood", "--mode", "bm25"], 0);
    assert_eq!(hits["results"].as_array().unwrap().len(), 1);
    assert_eq!(hits["results"][0]["path"], "renamed.md");
    assert_eq!(
        fs::read_to_string(root.join("personal.sqlite3")).unwrap(),
        "personal index sentinel"
    );
}

#[cfg(feature = "rag")]
#[test]
fn project_uses_config_from_parent_directory_without_environment_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let docs = root.join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("redwood.md"), "# Redwood\n\nRedwood procedure.\n").unwrap();
    fs::write(docs.join("second.md"), "# Second\n\nRedwood trees.\n").unwrap();
    fs::write(
        root.join(".pkms.toml"),
        r#"
[rag]
index_dir = "local/cache"
embedding_provider = "hash"
mode = "bm25"
limit = 1
max_token_budget = 100
"#,
    )
    .unwrap();

    let invoke = |args: &[&str]| {
        let output = Command::new(pkms_binary())
            .current_dir(&docs)
            .args(["project", "--output-format", "json"])
            .args(args)
            .env_remove("PKMS_RAG_EMBEDDING_PROVIDER")
            .env_remove("PKMS_RAG_EMBEDDING_MODEL")
            .env_remove("PKMS_RAG_FASTEMBED_MODEL_DIR")
            .env("PKMS_DB_ROOT", root.join("personal"))
            .env("PKMS_RAG_DB", root.join("personal.sqlite3"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    let index = invoke(&["index"]);
    assert_eq!(index["notes_seen"], 2);
    assert!(root.join("local/cache/pkms-project-rag.sqlite3").is_file());
    assert!(!root.join("personal.sqlite3").exists());
    let result = invoke(&["retrieve", "redwood"]);
    assert_eq!(result["mode"], "bm25");
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    let result = invoke(&["retrieve", "redwood", "--limit", "2"]);
    assert_eq!(result["results"].as_array().unwrap().len(), 2);
    let result = invoke(&["status", "--path", "."]);
    assert_eq!(result["index_exists"], false);
}
