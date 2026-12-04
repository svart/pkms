use super::*;

const NOTE_UUID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const HEADING_UUID: &str = "11111111-1111-4111-8111-111111111111";
const CHILD_UUID: &str = "22222222-2222-4222-8222-222222222222";

fn write_extract_fixture(db: &TestDb, root_properties: &str) -> std::path::PathBuf {
    let note_path = db.root().join("roam").join("source.org");
    db.write_roam(
        "source.org",
        &format!(
            r#":PROPERTIES:
:ID:       {NOTE_UUID}
:END:
#+title: Source Note

* Before
Before body.
** TODO [#A] Original Heading :tag:
:PROPERTIES:
:ID:       {HEADING_UUID}
{root_properties}:END:
SCHEDULED: <2026-06-09 Tue>
Body line.
#+begin_src rust
fn main() {{}}
#+end_src
*** Child With Own ID
:PROPERTIES:
:ID:       {CHILD_UUID}
:END:
Child body.
** After
After body.
"#
        ),
    );
    note_path
}

#[test]
fn test_extract_dry_run_does_not_write_files() {
    let db = TestDb::clean();
    let source_path = write_extract_fixture(&db, ":PROJECT: Alpha\n");
    let before = fs::read_to_string(&source_path).unwrap();

    let (stdout, _stderr, status) = db.run(&["extract", HEADING_UUID]);

    assert!(status.success(), "stdout: {stdout}");
    assert!(stdout.contains("dry-run"));
    assert!(stdout.contains("Original Heading"));
    assert_eq!(fs::read_to_string(&source_path).unwrap(), before);
    let roam_files = fs::read_dir(db.root().join("roam")).unwrap().count();
    assert_eq!(roam_files, 1, "dry-run should not create a note");
}

#[test]
fn test_extract_ndjson_dry_run_emits_single_json_line() {
    let db = TestDb::clean();
    write_extract_fixture(&db, "");

    let (stdout, _stderr, status) = db.run(&["--output-format", "ndjson", "extract", HEADING_UUID]);

    assert!(status.success(), "stdout: {stdout}");
    let value = assert_single_ndjson_object(&["extract", HEADING_UUID], &stdout);
    assert_eq!(value["uuid"], HEADING_UUID);
    assert_eq!(value["applied"], false);
}

#[test]
fn test_extract_apply_creates_note_and_replaces_subtree() {
    let db = TestDb::clean();
    let source_path = write_extract_fixture(&db, ":PROJECT: Alpha\n");

    let (value, status) = db.run_json(&["extract", HEADING_UUID, "Better Note Title", "--apply"]);

    assert!(status.success(), "extract failed: {value}");
    assert_eq!(value["uuid"], HEADING_UUID);
    assert_eq!(value["title"], "Better Note Title");
    assert_eq!(value["created"], true);
    assert_eq!(value["applied"], true);
    assert_eq!(
        value["replacement"],
        format!("** TODO [#A] [[id:{HEADING_UUID}][Original Heading]] :tag:")
    );

    let source = fs::read_to_string(&source_path).unwrap();
    assert!(source.contains("* Before\nBefore body.\n"));
    assert!(source.contains(&format!(
        "** TODO [#A] [[id:{HEADING_UUID}][Original Heading]] :tag:\n** After"
    )));
    assert!(!source.contains("Body line."));
    assert!(!source.contains("Child With Own ID"));

    let new_path = value["new_path"].as_str().unwrap();
    let extracted = fs::read_to_string(new_path).unwrap();
    assert!(extracted.contains(&format!(
        ":ID:       {HEADING_UUID}\n:END:\n#+title: Better Note Title"
    )));
    assert!(extracted.contains("** TODO [#A] Original Heading :tag:"));
    assert!(extracted.contains(":PROJECT: Alpha"));
    assert!(!extracted.contains(&format!(":ID:       {HEADING_UUID}\n:PROJECT: Alpha")));
    assert!(extracted.contains(&format!(":ID:       {CHILD_UUID}")));
    assert!(extracted.contains("SCHEDULED: <2026-06-09 Tue>"));
    assert!(extracted.contains("#+begin_src rust"));
}

#[test]
fn test_extract_default_title_uses_heading_title() {
    let db = TestDb::clean();
    write_extract_fixture(&db, "");

    let (value, status) = db.run_json(&["extract", HEADING_UUID, "--apply"]);

    assert!(status.success(), "extract failed: {value}");
    assert_eq!(value["title"], "Original Heading");
    let extracted = fs::read_to_string(value["new_path"].as_str().unwrap()).unwrap();
    assert!(extracted.contains("#+title: Original Heading"));
}

#[test]
fn test_extract_removes_empty_root_properties_drawer() {
    let db = TestDb::clean();
    write_extract_fixture(&db, "");

    let (value, status) = db.run_json(&["extract", HEADING_UUID, "--apply"]);

    assert!(status.success(), "extract failed: {value}");
    let extracted = fs::read_to_string(value["new_path"].as_str().unwrap()).unwrap();
    assert!(extracted.contains("** TODO [#A] Original Heading :tag:\nSCHEDULED:"));
    assert!(!extracted.contains(&format!(
        "** TODO [#A] Original Heading :tag:\n:PROPERTIES:\n:ID:       {HEADING_UUID}\n:END:"
    )));
}

#[test]
fn test_extract_rejects_note_level_uuid() {
    let db = TestDb::clean();
    write_extract_fixture(&db, "");

    let (stdout, _stderr, status) = db.run(&["--output-format", "json", "extract", NOTE_UUID]);

    assert!(!status.success());
    let value = assert_json_error_output(&["extract", NOTE_UUID], &stdout);
    assert!(value["error"].as_str().unwrap().contains("note-level UUID"));
}

#[test]
fn test_extract_rejects_unknown_uuid() {
    let db = TestDb::clean();
    write_extract_fixture(&db, "");

    let unknown = "99999999-9999-4999-8999-999999999999";
    let (stdout, _stderr, status) = db.run(&["--output-format", "json", "extract", unknown]);

    assert!(!status.success());
    let value = assert_json_error_output(&["extract", unknown], &stdout);
    assert!(value["error"].as_str().unwrap().contains("not found"));
}

#[test]
fn test_extract_rejects_duplicate_uuid_state() {
    let db = TestDb::clean();
    write_extract_fixture(&db, "");
    db.write_roam(
        "duplicate-heading.org",
        &format!(
            r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb
:END:
#+title: Duplicate Heading

* Duplicate
:PROPERTIES:
:ID:       {HEADING_UUID}
:END:
"#
        ),
    );

    let (stdout, _stderr, status) = db.run(&[
        "--output-format",
        "json",
        "extract",
        HEADING_UUID,
        "--apply",
    ]);

    assert!(!status.success());
    let value = assert_json_error_output(&["extract", HEADING_UUID], &stdout);
    assert!(value["error"].as_str().unwrap().contains("Duplicate UUID"));
    let source = fs::read_to_string(db.root().join("roam").join("source.org")).unwrap();
    assert!(source.contains("Original Heading"));
}

#[test]
fn test_extract_markdown_rebases_links_and_updates_inbound_references() {
    let dir = super::check::mixed_check_fixture();
    let root = dir.path().join("mixed");
    fs::create_dir(root.join("docs")).unwrap();
    let source = "# Manual\n\n## Topic\n\nKeep this.\n\n## Topic\n\n[Inside](#detail), [back](#topic), ![asset][logo].\n\n### Detail\n\nDetails.\n\n## Tail\n\n[Moved](#detail) and ![same asset][logo].\n\n[logo]: ../image.svg \"Logo title\"\n";
    write_file(&root.join("docs"), "manual.md", source);
    write_file(
        &root,
        "visitor.org",
        "#+title: Visitor\n\n[[file:docs/manual.md::#detail][See detail]]\n",
    );
    let invoke = |args: &[&str]| super::check::run_mixed_check(&root, args);
    let args = ["extract", "docs/manual.md#topic-1", "New topic"];
    let (preview, status) = invoke(&args);
    assert!(status.success(), "{preview}");
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["files_to_update"].as_array().unwrap().len(), 2);
    let new = PathBuf::from(preview["target"].as_str().unwrap());
    assert!(!new.exists());
    assert_eq!(
        fs::read_to_string(root.join("docs/manual.md")).unwrap(),
        source
    );

    let (report, status) = invoke(&[args[0], args[1], args[2], "--apply"]);
    assert!(status.success(), "{report}");
    assert_eq!(report["anchor"], "new-topic");
    let extracted = fs::read_to_string(new).unwrap();
    assert!(extracted.contains("[Inside](#detail)"), "{extracted}");
    assert!(
        extracted.contains("[back](../docs/manual.md#topic)"),
        "{extracted}"
    );
    assert!(
        extracted.contains("[logo]: ../image.svg \"Logo title\""),
        "{extracted}"
    );
    let kept = fs::read_to_string(root.join("docs/manual.md")).unwrap();
    assert!(
        kept.contains("[Read the extracted section](../roam/new_topic.md)"),
        "{kept}"
    );
    assert!(
        kept.contains("[Moved](../roam/new_topic.md#detail)"),
        "{kept}"
    );
    let org = fs::read_to_string(root.join("visitor.org")).unwrap();
    assert!(
        org.contains("[[file:roam/new_topic.md::#detail][See detail]]"),
        "{org}"
    );
    let (check, status) = invoke(&["check", "--file-links"]);
    assert!(status.success(), "{check}");
}

#[test]
fn test_extract_markdown_reports_linked_project_and_collision_blockers() {
    let dir = super::check::mixed_check_fixture();
    let root = dir.path().join("mixed");
    let linked = dir.path().join("linked");
    fs::create_dir(&linked).unwrap();
    let original = "# Sections\n\n## Topic\n\nParagraph.\n\n## Empty\n";
    write_file(&root, "source.md", original);
    write_file(&root, ".pkms.toml", "[links]\nother = '../linked'\n");
    write_file(&linked, "inbound.md", "[topic](../mixed/source.md#topic)\n");
    let invoke = |args: &[&str]| super::check::run_mixed_check(&root, args);
    let (preview, status) = invoke(&["extract", "source.md#topic"]);
    assert!(status.success(), "{preview}");
    assert_eq!(preview["blockers"].as_array().unwrap().len(), 1);
    let target = PathBuf::from(preview["target"].as_str().unwrap());
    for selector in ["source.md#topic", "source.md#empty"] {
        let (error, status) = invoke(&["extract", selector, "--apply"]);
        assert!(!status.success(), "{error}");
        assert!(!target.exists());
    }
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "keep me").unwrap();
    let (error, status) = invoke(&["extract", "source.md#topic", "--apply"]);
    assert!(!status.success(), "{error}");
    assert!(error.to_string().contains("already exists"), "{error}");
    assert_eq!(fs::read_to_string(target).unwrap(), "keep me");
    assert_eq!(
        fs::read_to_string(root.join("source.md")).unwrap(),
        original
    );
}
