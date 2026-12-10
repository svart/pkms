use super::{configure_test_command, pkms_binary, setup_test_config_home};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn project_command(root: &Path) -> (tempfile::TempDir, Command) {
    let config = setup_test_config_home();
    let mut command = Command::new(pkms_binary());
    configure_test_command(&mut command, config.path());
    command
        .args(["--project"])
        .arg(root)
        .env("PKMS_RAG_EMBEDDING_PROVIDER", "hash");
    (config, command)
}

fn run(root: &Path, args: &[&str], code: i32) -> Value {
    let (_config, mut command) = project_command(root);
    let output = command
        .args(["--output-format", "json"])
        .args(args)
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
fn project_ignores_paths_relative_to_its_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join(".pkms.toml"),
        r#"ignore_patterns = ["./features", "component/ignored/*.md", "scratch"]"#,
    )
    .unwrap();
    for path in [
        "features/worktree.md",
        "component/features/retained.md",
        "component/ignored/hidden.md",
        "component/ignored/deeper/retained.md",
        "scratch/root.md",
        "component/scratch/nested.md",
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# Feature inventory marker\n").unwrap();
    }

    let hits = run(root, &["query", "--title", "Feature inventory marker"], 0);
    let mut references: Vec<_> = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["ref"].as_str().unwrap())
        .collect();
    references.sort_unstable();
    assert_eq!(
        references,
        [
            "project:component/features/retained.md",
            "project:component/ignored/deeper/retained.md",
        ]
    );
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

    fs::write(root.join(".pkms.toml"), "").unwrap();
    let check = run(root, &["check"], 1);
    let diagnostics = check["issues"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics
            .iter()
            .any(|issue| issue["line"] == 5 && issue["message"] == "section missing")
    );
    assert!(
        diagnostics
            .iter()
            .any(|issue| issue["line"] == 7 && issue["target"] == "gone.bin")
    );
    assert_eq!(
        run(root, &["check", "--path-prefix", "topic.org"], 0)["issues"],
        serde_json::json!([])
    );
    let hits = run(root, &["query", "unique control phrase"], 0);
    let hit = &hits["results"][0];
    assert_eq!(hit["ref"], "project:topic.org");
    assert_eq!(hit["line"], 5);
    assert_eq!(hit["content_matches"][0]["heading"], "Known");
    let topic = run(root, &["get", "--links", "topic.org"], 0);
    let backlinks = topic["backlinks"].as_array().unwrap();
    assert!(
        backlinks
            .iter()
            .any(|edge| edge["target"]["line"] == 1 && edge["kind"] == "link")
    );
    let citation = backlinks
        .iter()
        .find(|edge| edge["kind"] == "citation")
        .unwrap();
    assert_eq!(citation["evidence"]["ref"], "project:article.tex");
    assert_eq!(citation["source"]["line"], 1);
    let guide = run(root, &["get", "--links", "Guide"], 0);
    assert_eq!(guide["backlinks"], serde_json::json!([]));
    assert!(
        guide["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| { edge["target"]["ref"] == "project:topic.org" })
    );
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

    let index = || {
        let (_config, mut command) = project_command(root);
        let output = command
            .current_dir(root.parent().unwrap())
            .args(["rag", "index"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    assert_eq!(
        run(root, &["rag", "status"], 0)["sources"][0]["index_exists"],
        false
    );
    assert!(!root.join(".data").exists());
    index();
    let status = run(root, &["rag", "status"], 0);
    assert_eq!(status["sources"][0]["indexed_notes"], 2);
    assert_eq!(status["sources"][0]["missing_notes"], 0);
    assert!(root.join(".data/pkms-rag.sqlite3").is_file());
    let hits = run(
        root,
        &[
            "rag",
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
    assert_eq!(
        hit["path"],
        root.join("paper.org").to_string_lossy().as_ref()
    );
    assert_eq!(hit["start_line"], 3);
    assert_eq!(hit["heading_path"][0], "[[pdf:paper.pdf::4][PDF p. 4]]");

    fs::rename(root.join("guide.md"), root.join("renamed.md")).unwrap();
    fs::write(
        root.join("paper.org"),
        "#+title: Paper\n\nA cedar control.\n",
    )
    .unwrap();
    let status = run(root, &["rag", "status"], 0);
    assert_eq!(status["sources"][0]["changed_notes"], 1);
    assert_eq!(status["sources"][0]["missing_notes"], 1);
    assert_eq!(status["sources"][0]["outside_scope_notes"], 1);
    index();
    let status = run(root, &["rag", "status"], 0);
    assert_eq!(status["sources"][0]["outside_scope_notes"], 0);
    let hits = run(root, &["rag", "retrieve", "redwood", "--mode", "bm25"], 0);
    assert_eq!(hits["results"].as_array().unwrap().len(), 1);
    assert_eq!(
        hits["results"][0]["path"],
        root.join("renamed.md").to_string_lossy().as_ref()
    );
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

    let config = setup_test_config_home();
    let invoke = |args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, config.path());
        let output = command
            .current_dir(&docs)
            .args(args)
            .env_remove("PKMS_RAG_EMBEDDING_PROVIDER")
            .env_remove("PKMS_RAG_EMBEDDING_MODEL")
            .env_remove("PKMS_RAG_FASTEMBED_MODEL_DIR")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };

    invoke(&["rag", "index"]);
    assert!(root.join("local/cache/pkms-rag.sqlite3").is_file());
    assert!(!root.join("personal.sqlite3").exists());
    let query = |limit: &[&str]| {
        let mut args = vec!["rag", "retrieve", "redwood", "--output-format", "json"];
        args.extend_from_slice(limit);
        serde_json::from_slice::<Value>(&invoke(&args)).unwrap()
    };
    let result = query(&[]);
    assert_eq!(result["results"][0]["mode"], "bm25");
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    assert_eq!(
        query(&["--limit", "2"])["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
