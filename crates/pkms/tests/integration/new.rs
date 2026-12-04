use super::*;

#[test]
fn test_new_dry_run() {
    let (_dir, root) = setup_db();
    let (stdout, _stderr, status) =
        run(&["--project", root.to_str().unwrap(), "new", "Test Title"]);
    assert!(status.success());
    assert!(stdout.contains("Test Title"));
    assert!(stdout.contains("dry-run"));
}

#[test]
fn test_new_create() {
    let (_dir, root) = setup_db();
    let (stdout, _stderr, status) = run(&[
        "--project",
        root.to_str().unwrap(),
        "new",
        "Fresh Note",
        "--create",
    ]);
    assert!(status.success());
    assert!(stdout.contains("created"));
}

#[test]
fn test_new_json() {
    let (_dir, root) = setup_db();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "new",
        "Test Note",
    ]);
    assert!(status.success());
    assert_eq!(v["title"], "Test Note");
    assert_eq!(v["created"], false);
    assert!(v.get("uuid").is_some());
}

#[test]
fn test_new_with_tags() {
    let (_dir, root) = setup_db();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "new",
        "Tagged New",
        "--create",
        "--tags",
        "foo,,bar",
    ]);
    assert!(status.success());
    assert_eq!(v["created"], true);
    let content = fs::read_to_string(v["path"].as_str().unwrap()).unwrap();
    assert!(
        content.contains("\n#+filetags: :foo:bar:\n"),
        "unexpected content:\n{content}"
    );
}

#[test]
fn test_new_with_multi_word_aliases() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();
    let (v, status) = run_json(&[
        "--project",
        db,
        "--output-format",
        "json",
        "new",
        "Aliased New",
        "--create",
        "--aliases",
        "Alias One,Alias Two",
    ]);
    assert!(status.success(), "new failed: {v}");

    let path = v["path"].as_str().unwrap();
    let content = fs::read_to_string(path).unwrap();
    assert_eq!(content.matches(":PROPERTIES:").count(), 1);
    assert!(content.contains(r#":ROAM_ALIASES: "Alias One" "Alias Two""#));

    let (resolved, status) = run_json(&[
        "--project",
        db,
        "--output-format",
        "json",
        "resolve",
        "--title",
        "Alias One",
    ]);
    assert!(status.success(), "resolve failed: {resolved}");
    let titles: Vec<&str> = resolved["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["title"].as_str())
        .collect();
    assert!(
        titles.contains(&"Aliased New"),
        "expected new note to resolve by multi-word alias, got: {resolved}"
    );
}

#[test]
fn test_new_with_heading() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();
    let note_dir = root.join("roam").join("common");
    let note_path = note_dir.join("test-heading-note.org");
    fs::write(
        &note_path,
        r#":PROPERTIES:
:ID:       11111111-1111-4111-8111-111111111111
:END:
#+title: Test Heading Note

* My Heading
Some content
"#,
    )
    .unwrap();

    let (stdout, _stderr, status) = run(&[
        "--project",
        db,
        "new",
        "Test Heading Note",
        "--create",
        "--heading",
        "My Heading",
    ]);
    assert!(status.success(), "stdout: {}", stdout);
    assert!(stdout.contains("Heading UUID"));

    let content = std::fs::read_to_string(&note_path).unwrap();
    let id_count = content.matches(":ID:").count();
    assert_eq!(id_count, 2, "should have note-level and heading-level IDs");
}

#[test]
fn test_new_with_heading_json() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();
    let note_dir = root.join("roam").join("common");
    let note_path = note_dir.join("json-heading-test.org");
    fs::write(
        &note_path,
        r#":PROPERTIES:
:ID:       22222222-2222-4222-8222-222222222222
:END:
#+title: JSON Heading Test

* JSON Section
Some content
"#,
    )
    .unwrap();

    let (v, status) = run_json(&[
        "--project",
        db,
        "--output-format",
        "json",
        "new",
        "JSON Heading Test",
        "--create",
        "--heading",
        "JSON Section",
    ]);
    assert!(status.success());
    assert!(v.get("heading").is_some());
    assert_eq!(v["uuid"], "22222222-2222-4222-8222-222222222222");
    assert_eq!(v["filename"], "json-heading-test.org");
    assert_eq!(v["path"], note_path.to_string_lossy().to_string());
    assert_eq!(v["heading"]["title"], "JSON Section");
    assert!(v["heading"]["uuid"].is_string());
}

#[test]
fn test_new_with_heading_matches_todo_heading_title() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();
    let note_path = root
        .join("roam")
        .join("common")
        .join("todo-heading-test.org");
    fs::write(
        &note_path,
        r#":PROPERTIES:
:ID:       33333333-3333-4333-8333-333333333333
:END:
#+title: TODO Heading Test

* TODO My Heading :work:
Some content
"#,
    )
    .unwrap();

    let (v, status) = run_json(&[
        "--project",
        db,
        "--output-format",
        "json",
        "new",
        "TODO Heading Test",
        "--create",
        "--heading",
        "My Heading",
    ]);
    assert!(status.success(), "heading creation failed: {v}");
    assert_eq!(v["heading"]["title"], "My Heading");

    let content = fs::read_to_string(&note_path).unwrap();
    assert_eq!(content.matches(":ID:").count(), 2);
}

#[test]
fn test_new_with_heading_adds_id_to_existing_properties_drawer() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();
    let note_path = root
        .join("roam")
        .join("common")
        .join("heading-existing-properties.org");
    fs::write(
        &note_path,
        r#":PROPERTIES:
:ID:       44444444-4444-4444-8444-444444444444
:END:
#+title: Heading Properties Test

* Existing Properties
:PROPERTIES:
:PROJECT: Alpha
:END:
Some content
"#,
    )
    .unwrap();

    let (v, status) = run_json(&[
        "--project",
        db,
        "--output-format",
        "json",
        "new",
        "Heading Properties Test",
        "--create",
        "--heading",
        "Existing Properties",
    ]);
    assert!(status.success(), "heading creation failed: {v}");

    let content = fs::read_to_string(&note_path).unwrap();
    assert_eq!(content.matches("* Existing Properties").count(), 1);
    assert_eq!(content.matches(":PROPERTIES:").count(), 2);
    assert!(content.contains(":PROJECT: Alpha\n:ID:"));
}

fn created_note_content(stdout: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["created"], true);
    fs::read_to_string(v["path"].as_str().unwrap()).unwrap()
}

#[test]
fn test_new_with_body_from_file() {
    let (dir, root) = setup_db();
    let body_path = dir.path().join("body.org");
    fs::write(&body_path, "\n* Section\nBody text").unwrap();
    let (stdout, stderr, status) = run(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "new",
        "Body From File",
        "--create",
        "--tags",
        "foo",
        "--body",
        body_path.to_str().unwrap(),
    ]);
    assert!(status.success(), "new failed: {stderr}");

    let content = created_note_content(&stdout);
    assert!(
        content.ends_with("#+title: Body From File\n#+filetags: :foo:\n\n* Section\nBody text\n"),
        "unexpected content:\n{content}"
    );
    assert_eq!(content.matches(":PROPERTIES:").count(), 1);
}

#[test]
fn test_new_with_body_from_stdin() {
    let (_dir, root) = setup_db();
    let (stdout, stderr, status) = run_with_stdin(
        &[
            "--project",
            root.to_str().unwrap(),
            "--output-format",
            "json",
            "new",
            "Body From Stdin",
            "--create",
            "--body",
            "-",
        ],
        "* From stdin\n",
    );
    assert!(status.success(), "new failed: {stderr}");

    let content = created_note_content(&stdout);
    assert!(
        content.ends_with("#+title: Body From Stdin\n* From stdin\n"),
        "unexpected content:\n{content}"
    );
}

#[test]
fn test_new_body_requires_create() {
    let (_dir, root) = setup_db();
    let (_stdout, stderr, status) = run_with_stdin(
        &[
            "--project",
            root.to_str().unwrap(),
            "new",
            "No Create",
            "--body",
            "-",
        ],
        "text\n",
    );
    assert!(!status.success());
    assert!(stderr.contains("--create"), "stderr: {stderr}");
}

#[test]
fn test_new_body_conflicts_with_heading() {
    let (_dir, root) = setup_db();
    let (_stdout, stderr, status) = run_with_stdin(
        &[
            "--project",
            root.to_str().unwrap(),
            "new",
            "Some Note",
            "--create",
            "--heading",
            "Section",
            "--body",
            "-",
        ],
        "text\n",
    );
    assert!(!status.success());
    assert!(stderr.contains("--heading"), "stderr: {stderr}");
}

#[test]
fn test_new_body_missing_file_creates_nothing() {
    let (dir, root) = setup_db();
    let missing = dir.path().join("missing.org");
    let (_stdout, stderr, status) = run(&[
        "--project",
        root.to_str().unwrap(),
        "new",
        "Missing Body",
        "--create",
        "--body",
        missing.to_str().unwrap(),
    ]);
    assert!(!status.success());
    assert!(
        stderr.contains("Failed to read note body"),
        "stderr: {stderr}"
    );
    assert!(!contains_file_with(&root, "missing_body"));
}

#[test]
fn test_new_rejects_invalid_tags_and_creates_nothing() {
    for tag in ["foo bar", "foo:bar"] {
        let (_dir, root) = setup_db();
        let (_stdout, stderr, status) = run(&[
            "--project",
            root.to_str().unwrap(),
            "new",
            "Bad Tag",
            "--create",
            "--tags",
            tag,
        ]);
        assert!(!status.success(), "tag {tag:?} was accepted");
        assert!(stderr.contains("Invalid org tag"), "stderr: {stderr}");
        assert!(!contains_file_with(&root, "bad_tag"));
    }
}

fn contains_file_with(dir: &std::path::Path, needle: &str) -> bool {
    fs::read_dir(dir).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            contains_file_with(&path, needle)
        } else {
            path.to_string_lossy().contains(needle)
        }
    })
}

#[test]
fn test_new_with_db_override_ignores_config_absolute_new_notes_dir() {
    let (_config_dir, config_root) = setup_db();
    let (_dir, root) = setup_db();
    let config_root = config_root.to_str().unwrap();
    let config =
        format!("default_project = \"{config_root}\"\nnew_notes_dir = \"{config_root}/roam\"\n");
    let (stdout, stderr, status) = run_with_config(
        &[
            "--project",
            root.to_str().unwrap(),
            "--output-format",
            "json",
            "new",
            "Override Target",
            "--create",
        ],
        &config,
    );
    assert!(status.success(), "new failed: {stderr}");

    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    let path = std::path::PathBuf::from(v["path"].as_str().unwrap());
    assert!(
        path.starts_with(root.join("roam")),
        "note written outside --project: {}",
        path.display()
    );
    assert!(!contains_file_with(
        std::path::Path::new(config_root),
        "override_target"
    ));
}

#[test]
fn test_new_markdown_creates_and_appends_native_headings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("authoring");
    fs::create_dir(&root).unwrap();
    write_file(&root, ".pkms.toml", "new_notes_dir = 'docs'\n");
    let invoke = |args: &[&str]| super::check::run_mixed_check(&root, args);
    let (preview, status) = invoke(&["new", "Field Guide", "--format", "markdown"]);
    assert!(status.success(), "{preview}");
    assert_eq!(preview["format"], "markdown");
    assert_eq!(preview["created"], false);
    assert!(!root.join("docs").exists());

    let (created, status) = invoke(&["new", "Field Guide", "--format", "markdown", "--create"]);
    assert!(status.success(), "{created}");
    assert!(created.get("uuid").is_none());
    let path = root.join("docs/field_guide.md");
    assert_eq!(created["path"], path.to_str().unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Field Guide\n");
    let (collision, status) = invoke(&["new", "Field Guide", "--format", "markdown", "--create"]);
    assert!(!status.success(), "{collision}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Field Guide\n");

    let original = "---\ntags: [leave-as-content]\n---\n\n# Field Guide\n\n- [ ] Leave this checkbox\n\n## Setup\n";
    fs::write(&path, original).unwrap();
    let (section, status) = invoke(&[
        "new",
        "docs/field_guide.md",
        "--create",
        "--heading",
        "Setup",
    ]);
    assert!(status.success(), "{section}");
    assert!(section.get("uuid").is_none());
    assert_eq!(section["heading"]["anchor"], "setup-1");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{original}\n## Setup\n")
    );
    let (get, status) = invoke(&["get", "docs/field_guide.md#setup-1"]);
    assert!(status.success(), "{get}");
    assert_eq!(get["line"], section["heading"]["line"]);
    assert_eq!(get["content"], "## Setup\n");
}

#[cfg(unix)]
#[test]
fn test_new_markdown_rejects_symlinked_destination_directory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("authoring");
    let outside = dir.path().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    write_file(&root, ".pkms.toml", "new_notes_dir = 'docs'\n");
    std::os::unix::fs::symlink(&outside, root.join("docs")).unwrap();
    let (report, status) = super::check::run_mixed_check(
        &root,
        &["new", "Field Guide", "--format", "markdown", "--create"],
    );
    assert!(!status.success(), "{report}");
    assert!(fs::read_dir(outside).unwrap().next().is_none());
}
