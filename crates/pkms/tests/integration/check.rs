use super::*;

#[test]
fn test_check_human() {
    let (_dir, root) = setup_db();
    let (stdout, _stderr, status) = run(&["--project", root.to_str().unwrap(), "check"]);
    assert!(!status.success());
    assert!(stdout.contains("documents,"), "stdout: {}", stdout);
    assert!(stdout.contains("Broken Note"), "stdout: {}", stdout);
}

#[test]
fn test_check_json() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();
    let (v, status) = run_json(&["--project", db, "--output-format", "json", "check"]);
    assert!(!status.success());
    assert!(v.get("stats").is_some());
    assert_eq!(v["healthy"], false);
    assert!(!issues(&v, "id_link").is_empty());
    assert!(!issues(&v, "filetags").is_empty());
    assert!(!issues(&v, "duplicate_id").is_empty());

    let (orphans, status) = run_json(&["--project", db, "--output-format", "json", "orphans"]);
    assert!(status.success());
    assert!(orphans["count"].as_u64().unwrap() > 0);
}

#[test]
fn test_check_filetags_reports_file_once_when_heading_ids_exist() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "bad-filetags-heading.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Bad Filetags Heading
#+filetags: bad

* Heading
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--filetags",
    ]);
    assert!(!status.success(), "check should report bad filetags: {v}");
    assert_eq!(issues(&v, "filetags").len(), 1);
}

#[test]
fn test_check_ignores_missing_agenda_filetag() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "planned-task.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Planned Task

* TODO Planned task
SCHEDULED: <2026-06-04 Thu>
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
    ]);
    assert!(
        status.success(),
        "check should ignore missing agenda filetags: {v}"
    );
    assert!(
        v.get("agenda_issues").is_none(),
        "agenda_issues should not be emitted"
    );
}

#[test]
fn test_check_ignores_links_inside_uppercase_source_blocks() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "uppercase-src.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Uppercase Source Block

#+BEGIN_SRC org
[[id:bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb]]
* TODO Not a task
#+END_SRC
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);

    assert!(
        status.success(),
        "check should ignore source block links: {v}"
    );
    assert_eq!(issues(&v, "id_link").len(), 0);
}

#[test]
fn test_check_file_links_human() {
    let (_dir, root) = setup_db();
    let (stdout, _stderr, status) =
        run(&["--project", root.to_str().unwrap(), "check", "--file-links"]);
    assert!(!status.success());
    assert!(stdout.contains("file:"));
    assert!(stdout.contains("File Link Note"));
}

#[test]
fn test_check_help_shows_remote_file_links_flag() {
    let (stdout, _stderr, status) = run(&["check", "--help"]);
    assert!(status.success());
    assert!(stdout.contains("--remote-file-links"), "stdout: {}", stdout);
}

#[test]
#[cfg(not(feature = "ssh"))]
fn test_check_remote_file_links_requires_ssh_feature() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "remote.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Remote

[[file:/ssh:example.com:/tmp/file.txt]]
"#,
    );

    let (stdout, stderr, status) = run(&[
        "--project",
        root.to_str().unwrap(),
        "check",
        "--remote-file-links",
    ]);
    assert!(!status.success());
    assert!(stdout.is_empty(), "stdout: {}", stdout);
    assert!(
        stderr.contains(
            "SSH file-link checks are not available in this build. Rebuild with --features ssh."
        ),
        "stderr: {}",
        stderr
    );
}

#[test]
#[cfg(feature = "ssh")]
fn test_check_remote_file_links_reports_unsupported_targets() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "remote.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Remote

[[file:/ssh:jump|example.com:/tmp/file.txt]]
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--remote-file-links",
    ]);
    assert!(
        !status.success(),
        "remote target should be unsupported: {v}"
    );
    assert_eq!(v["healthy"], false);
    let errors = issues(&v, "remote_file_link");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["backend"], "ssh");
    assert_eq!(errors[0]["error_kind"], "unsupported");
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("multi-hop TRAMP syntax")
    );
}

#[test]
#[ignore = "requires PKMS_TEST_SSH_TARGET, PKMS_TEST_SSH_PATH, and PKMS_TEST_SSH_MISSING_PATH"]
#[cfg(feature = "ssh")]
fn test_check_remote_file_links_live_ssh() {
    let target = std::env::var("PKMS_TEST_SSH_TARGET")
        .expect("set PKMS_TEST_SSH_TARGET to user@host or user@host#port");
    let existing_path = std::env::var("PKMS_TEST_SSH_PATH")
        .expect("set PKMS_TEST_SSH_PATH to an existing absolute remote path");
    let missing_path = std::env::var("PKMS_TEST_SSH_MISSING_PATH")
        .expect("set PKMS_TEST_SSH_MISSING_PATH to a missing absolute remote path");
    assert!(
        existing_path.starts_with('/'),
        "PKMS_TEST_SSH_PATH must be absolute"
    );
    assert!(
        missing_path.starts_with('/'),
        "PKMS_TEST_SSH_MISSING_PATH must be absolute"
    );

    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "remote.org",
        &format!(
            r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Remote

[[file:/ssh:{target}:{existing_path}]]
[[file:/ssh:{target}:{missing_path}]]
"#,
        ),
    );

    let (stdout, stderr, status) = run(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--remote-file-links",
    ]);
    let v = assert_json_output(&["check", "--remote-file-links"], &stdout);

    assert!(
        !status.success(),
        "missing remote path should make check unhealthy\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(v["healthy"], false);
    let broken = issues(&v, "remote_file_link");
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0]["error_kind"], "not_found");
    assert_eq!(broken[0]["target"], format!("/ssh:{target}:{missing_path}"));
}

#[test]
fn test_check_file_links_skips_ssh_targets_without_remote_flag() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "remote.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Remote

[[file:/ssh:example.com:/tmp/missing.txt::needle]]
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);

    assert!(status.success(), "check should skip remote targets: {v}");
    assert_eq!(v["healthy"], true);
    assert_eq!(issues(&v, "file_link").len(), 0);
}

#[test]
fn test_check_file_links_json() {
    let (_dir, root) = setup_db();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);
    assert!(!status.success());
    let broken_files = issues(&v, "file_link");
    assert!(!broken_files.is_empty(), "expected broken file links");
    assert!(broken_files[0]["title"].is_string());
    assert!(broken_files[0]["target"].is_string());
    assert!(
        v["stats"].is_null(),
        "stats should not appear with --file-links only"
    );
    assert!(
        issues(&v, "id_link").is_empty(),
        "broken_links should not appear with --file-links only"
    );
}

#[test]
fn test_check_plain_file_uri_links_json() {
    let (_dir, root) = setup_clean_db();
    let existing = root.join("existing.txt");
    let missing = root.join("missing.txt");
    fs::write(&existing, b"exists").unwrap();
    db_write(
        &root,
        "plain-file-uri.org",
        &format!(
            r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Plain File URI

file://{}
file://{}
"#,
            existing.display(),
            missing.display()
        ),
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);

    assert!(!status.success());
    let broken_files = issues(&v, "file_link");
    assert_eq!(broken_files.len(), 1);
    assert_eq!(broken_files[0]["title"], "Plain File URI");
    assert_eq!(
        broken_files[0]["target"],
        format!("file://{}", missing.display())
    );
}

#[test]
fn test_check_file_links_accepts_line_numbers_and_implicit_file_prefix() {
    let (_dir, root) = setup_clean_db();
    let target = root.join("target.txt");
    fs::write(&target, b"first\nsecond\n").unwrap();
    db_write(
        &root,
        "line-number-file-links.org",
        &format!(
            r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Line Number File Links

[[file:{}::2][explicit file link]]
[[{}::2][implicit file link]]
"#,
            target.display(),
            target.display()
        ),
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);

    assert!(status.success(), "line-number file links should pass: {v}");
    assert!(issues(&v, "file_link").is_empty());

    db_write(
        &root,
        "bad-search.org",
        &format!("[[file:{}::absent]]\n", target.display()),
    );
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);
    assert!(!status.success());
    assert_eq!(issues(&v, "file_link")[0]["message"], "section missing");
}

#[cfg(unix)]
#[test]
fn explicit_local_file_links_resolve_outside_the_project() {
    let (_dir, root) = setup_clean_db();
    let user_home = tempfile::tempdir().unwrap();
    let external = user_home.path().join("guide.md");
    fs::write(&external, "# Guide\nSecond line\n").unwrap();
    let missing = user_home.path().join("missing.md");
    db_write(
        &root,
        "external.org",
        &format!(
            "#+title: External files\n\n[[file:{}::2]]\n[[file:~/guide.md]]\n[[file:{}/]]\n[[file:{}]]\n",
            external.display(),
            user_home.path().display(),
            missing.display()
        ),
    );
    fs::write(
        root.join("external.md"),
        format!(
            "# External Markdown\n\n[Absolute]({})\n[Home](~/guide.md)\n",
            external.display()
        ),
    )
    .unwrap();

    let config_home = setup_test_config_home();
    let run = |command: &[&str]| {
        let mut process = Command::new(pkms_binary());
        configure_test_command(&mut process, config_home.path());
        let output = process
            .env("HOME", user_home.path())
            .args([
                "--project",
                root.to_str().unwrap(),
                "--output-format",
                "json",
            ])
            .args(command)
            .output()
            .unwrap();
        let data = serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
        (data, output.status)
    };

    for command in [
        &["check", "--file-links"][..],
        &["validate", "roam/external.org"][..],
    ] {
        let (data, status) = run(command);
        assert_eq!(status.success(), command[0] == "validate");
        assert_eq!(data["healthy"], false);
        let broken = issues(&data, "file_link");
        assert_eq!(broken.len(), 1, "{data}");
        assert_eq!(broken[0]["target"], format!("file:{}", missing.display()));
        assert_eq!(broken[0]["message"], "target missing or inaccessible");
    }
    let (data, status) = run(&["get", "external.md", "--links"]);
    assert!(status.success());
    let links = data["links"].as_array().unwrap();
    assert_eq!(links.len(), 2);
    let canonical = external.canonicalize().unwrap();
    for link in links {
        assert_eq!(link["asset"]["path"], canonical.to_str().unwrap());
        assert!(link["target"].is_null());
        assert!(link.get("issue").is_none());
    }
}

#[test]
fn test_check_file_links_deterministic_order() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "beta.org",
        r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
#+title: Beta

[[file:beta-missing.org]]
"#,
    );
    db_write(
        &root,
        "alpha.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Alpha

[[file:zeta-missing.org]]
[[file:alpha-missing.org]]
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);

    assert!(!status.success());
    let observed: Vec<_> = issues(&v, "file_link")
        .iter()
        .map(|entry| {
            (
                entry["uuid"].as_str().unwrap().to_string(),
                entry["title"].as_str().unwrap().to_string(),
                entry["target"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        observed,
        vec![
            (
                "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa".to_string(),
                "Alpha".to_string(),
                "file:zeta-missing.org".to_string(),
            ),
            (
                "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa".to_string(),
                "Alpha".to_string(),
                "file:alpha-missing.org".to_string(),
            ),
            (
                "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb".to_string(),
                "Beta".to_string(),
                "file:beta-missing.org".to_string(),
            ),
        ]
    );
}

#[test]
fn test_check_attachment_links_human() {
    let (_dir, root) = setup_db();
    let (stdout, _stderr, status) = run(&[
        "--project",
        root.to_str().unwrap(),
        "check",
        "--attachment-links",
    ]);
    assert!(!status.success());
    assert!(stdout.contains("attachment:"));
    assert!(stdout.contains("Attachment Link Note"));
}

#[test]
fn test_check_attachment_links_json() {
    let (_dir, root) = setup_db();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--attachment-links",
    ]);
    assert!(!status.success());
    let broken_attach = issues(&v, "attachment_link");
    assert!(
        !broken_attach.is_empty(),
        "expected broken attachment links"
    );
    assert!(broken_attach[0]["title"].is_string());
    assert!(broken_attach[0]["target"].is_string());
    assert!(
        !broken_attach
            .iter()
            .any(|entry| entry["target"] == "attachment:image.png"),
        "org-attach hashed path should be treated as existing"
    );
    assert!(
        v["stats"].is_null(),
        "stats should not appear with --attachment-links only"
    );
}

#[test]
fn test_check_attachment_links_deterministic_order() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "beta.org",
        r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
#+title: Beta

[[attachment:beta.png]]
"#,
    );
    db_write(
        &root,
        "alpha.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Alpha

[[attachment:zeta.png]]
[[attachment:alpha.png]]
"#,
    );

    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--attachment-links",
    ]);

    assert!(!status.success());
    let observed: Vec<_> = issues(&v, "attachment_link")
        .iter()
        .map(|entry| {
            (
                entry["uuid"].as_str().unwrap().to_string(),
                entry["title"].as_str().unwrap().to_string(),
                entry["target"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        observed,
        vec![
            (
                "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa".to_string(),
                "Alpha".to_string(),
                "attachment:zeta.png".to_string(),
            ),
            (
                "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa".to_string(),
                "Alpha".to_string(),
                "attachment:alpha.png".to_string(),
            ),
            (
                "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb".to_string(),
                "Beta".to_string(),
                "attachment:beta.png".to_string(),
            ),
        ]
    );
}

#[test]
fn test_check_file_and_attachment_links_json() {
    let (_dir, root) = setup_db();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
        "--attachment-links",
    ]);
    assert!(!status.success());
    assert!(!issues(&v, "file_link").is_empty());
    assert!(!issues(&v, "attachment_link").is_empty());
    assert!(
        v["stats"].is_null(),
        "stats should not appear without --stats flag"
    );
}

#[test]
fn test_check_id_links_json() {
    let (_dir, root) = setup_db();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);
    assert!(!status.success());
    assert!(!issues(&v, "id_link").is_empty());
    assert!(issues(&v, "id_link")[0]["uuid"].is_string());
    assert!(
        issues(&v, "file_link").is_empty(),
        "expected no file links with --id-links only"
    );
    assert!(
        issues(&v, "attachment_link").is_empty(),
        "expected no attachment links with --id-links only"
    );
}

#[test]
fn test_check_heading_equals_primary() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "note.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note

* Heading
:PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
"#,
    );
    let (v, _status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);
    let dups: Vec<&str> = issues(&v, "duplicate_id")
        .into_iter()
        .map(|d| d["target"].as_str().unwrap())
        .collect();
    assert!(
        dups.contains(&"aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa"),
        "scenario #2: heading equals own primary, got: {:?}",
        dups
    );
}

#[test]
fn test_check_heading_heading_same_file() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "note.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note

* Heading One
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
* Heading Two
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
"#,
    );
    let (v, _status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);
    let dups: Vec<&str> = issues(&v, "duplicate_id")
        .into_iter()
        .map(|d| d["target"].as_str().unwrap())
        .collect();
    assert!(
        dups.contains(&"bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb"),
        "scenario #3: two headings share UUID, got: {:?}",
        dups
    );
}

#[test]
fn test_check_primary_equals_heading_other_file() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "note_a.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note A

* Section
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
"#,
    );
    db_write(
        &root,
        "note_b.org",
        r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
#+title: Note B
"#,
    );
    let (v, _status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);
    let dups: Vec<&str> = issues(&v, "duplicate_id")
        .into_iter()
        .map(|d| d["target"].as_str().unwrap())
        .collect();
    assert!(
        dups.contains(&"bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb"),
        "scenario #4: primary of B equals heading of A, got: {:?}",
        dups
    );
}

#[test]
fn test_check_heading_heading_cross_file() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "note_a.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note A

* Section
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
"#,
    );
    db_write(
        &root,
        "note_b.org",
        r#":PROPERTIES:
:ID:       cccccccc-cccc-4ccc-cccc-cccccccccccc
:END:
#+title: Note B

* Section
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
"#,
    );
    let (v, _status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);
    let dups: Vec<&str> = issues(&v, "duplicate_id")
        .into_iter()
        .map(|d| d["target"].as_str().unwrap())
        .collect();
    assert!(
        dups.contains(&"bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb"),
        "scenario #5: heading in A equals heading in B, got: {:?}",
        dups
    );
}

#[test]
fn test_check_self_link_uuid() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "self_link.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Self-Link Note

[[id:aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa]]
"#,
    );
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--self-links",
    ]);
    assert!(!status.success(), "check should report issues");
    let self_links = issues(&v, "self_link");
    assert_eq!(self_links.len(), 1);
    assert_eq!(self_links[0]["title"], "Self-Link Note");
    assert_eq!(
        self_links[0]["target"],
        "id:aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa"
    );
    assert!(self_links[0]["suggestion"].is_null());
}

#[test]
fn test_check_self_link_file() {
    let (_dir, root) = setup_clean_db();
    std::fs::write(
        root.join("self_file.org"),
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Self-File Note

[[file:self_file.org]]
"#,
    )
    .unwrap();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--self-links",
    ]);
    assert!(!status.success(), "check should report issues");
    let self_links = issues(&v, "self_link");
    assert_eq!(self_links.len(), 1);
    assert_eq!(self_links[0]["title"], "Self-File Note");
    assert_eq!(self_links[0]["target"], "file:self_file.org");
}

#[test]
fn test_check_self_link_heading_self_link_detected() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "note.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note

* Heading
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:

[[id:bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb]]
"#,
    );
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--self-links",
    ]);
    assert!(
        !status.success(),
        "heading linking to its own UUID should be detected as self-link"
    );
    let self_links = issues(&v, "self_link");
    assert_eq!(
        self_links.len(),
        1,
        "expected heading self-link, got: {:?}",
        self_links
    );
    assert_eq!(
        self_links[0]["target"],
        "id:bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb"
    );
}

#[test]
fn test_check_self_link_file_with_headings_suggestion() {
    let (_dir, root) = setup_clean_db();
    std::fs::write(
        root.join("note.org"),
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note with Heading

* Section
:PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:

[[file:note.org]]
"#,
    )
    .unwrap();
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--self-links",
    ]);
    assert!(!status.success(), "check should report issues");
    let self_links = issues(&v, "self_link");
    assert_eq!(self_links.len(), 1);
    assert!(
        self_links[0]["suggestion"].is_string(),
        "expected suggestion when file has heading UUIDs"
    );
    let suggestion = self_links[0]["suggestion"].as_str().unwrap();
    assert!(
        suggestion.contains("aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa"),
        "suggestion should mention primary UUID: {}",
        suggestion
    );
}

#[test]
fn test_check_self_link_no_false_positive() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "note_a.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note A

[[id:bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb]]
"#,
    );
    db_write(
        &root,
        "note_b.org",
        r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
#+title: Note B
"#,
    );
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--self-links",
    ]);
    assert!(status.success(), "cross-links should not be self-links");
    let self_links = issues(&v, "self_link");
    assert!(
        self_links.is_empty(),
        "expected no self-links, got: {:?}",
        self_links
    );
}

#[test]
fn test_check_self_link_implicit_with_all_checks() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "self_link.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Self-Link Note

[[id:aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa]]
"#,
    );
    let (v, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
    ]);
    assert!(!status.success());
    let self_links = issues(&v, "self_link");
    assert_eq!(
        self_links.len(),
        1,
        "self-link should be reported even without --self-links flag"
    );
}

#[test]
fn test_heading_uuid_duplicate_detection() {
    let (_dir, root) = setup_db();
    let db = root.to_str().unwrap();

    let note_dir = root.join("roam").join("common");

    fs::write(
        note_dir.join("dup-heading-1.org"),
        r#":PROPERTIES:
:ID:       dededede-dede-4ded-8ded-dededededede
:END:
#+title: Dup Heading 1

* Section
:PROPERTIES:
:ID:       efefefef-efef-4efe-8efe-efefefefefef
:END:
"#,
    )
    .unwrap();

    fs::write(
        note_dir.join("dup-heading-2.org"),
        r#":PROPERTIES:
:ID:       fafafafa-fafa-4faf-8faf-fafafafafafa
:END:
#+title: Dup Heading 2

* Section
:PROPERTIES:
:ID:       efefefef-efef-4efe-8efe-efefefefefef
:END:
"#,
    )
    .unwrap();

    let (v, status) = run_json(&[
        "--project",
        db,
        "--output-format",
        "json",
        "check",
        "--id-links",
    ]);
    assert!(!status.success(), "check should report issues");
    let dups = issues(&v, "duplicate_id");
    let clash = dups
        .iter()
        .find(|d| d["target"] == "efefefef-efef-4efe-8efe-efefefefefef");
    assert!(
        clash.is_some(),
        "should report clashing heading UUID, got dups: {:?}",
        dups
    );
}

#[test]
fn test_check_self_link_human_output() {
    let (_dir, root) = setup_clean_db();
    db_write(
        &root,
        "self_link.org",
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Self-Link Note

[[id:aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa]]
"#,
    );
    let (stdout, _stderr, status) = run(&["--project", root.to_str().unwrap(), "check"]);
    assert!(!status.success());
    assert!(
        stdout.contains("link points to its own document"),
        "human output should mention self-referencing links, got: {}",
        stdout
    );
    assert!(
        stdout.contains("Self-Link Note"),
        "human output should mention the note title, got: {}",
        stdout
    );
}

pub(super) fn mixed_check_fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("mixed");
    fs::create_dir(&root).unwrap();
    write_file(&root, ".pkms.toml", "");
    write_file(
        &root,
        "note.org",
        "#+title: Org note\n\n* API\n:PROPERTIES:\n:CUSTOM_ID: org-api\n:END:\n\n[[file:guide.md::#repeat-1][Second heading]]\n",
    );
    write_file(
        &root,
        "guide.md",
        "# Guide\n\n## Repeat\n\n## Repeat\n\n[Org API][api]\n\n![Image](image.svg)\n\n[api]: note.org#org-api\n",
    );
    write_file(&root, "image.svg", "<svg/>");
    dir
}

pub(super) fn run_mixed_check(root: &Path, args: &[&str]) -> (serde_json::Value, ExitStatus) {
    let config = setup_test_config_home();
    let mut command = Command::new(pkms_binary());
    configure_test_command(&mut command, config.path());
    let result = command
        .current_dir(root)
        .args(args)
        .args(["--output-format", "json"])
        .output()
        .unwrap();
    let value = serde_json::from_slice(&result.stdout).unwrap_or_else(|_| {
        panic!(
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        )
    });
    (value, result.status)
}

#[test]
fn test_check_mixed_local_project_without_web() {
    let dir = mixed_check_fixture();
    let root = dir.path().join("mixed");
    let (report, status) = run_mixed_check(&root, &["check", "--file-links"]);
    assert!(status.success(), "{report}");
    assert_eq!(report["healthy"], true);

    write_file(
        &root,
        "broken.md",
        "# Broken\n\n[Absent][target]\n\n[target]: guide.md#repeat-2\n",
    );
    let (report, status) = run_mixed_check(&root, &["check", "--file-links"]);
    assert_eq!(status.code(), Some(1), "{report}");
    let issues = report["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 1, "{report}");
    assert_eq!(issues[0]["line"], 3);
    assert_eq!(issues[0]["target"], "guide.md#repeat-2");
    assert_eq!(issues[0]["message"], "section missing");
}

#[test]
fn scoped_check_resolves_targets_outside_the_selected_prefix_and_reports_pdf_coverage() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("unrelated.md"), "[Missing](missing.md)\n").unwrap();
    fs::write(root.join("target.md"), "# Destination\n").unwrap();
    fs::write(root.join("unreadable.pdf"), b"%PDF-1.0\n").unwrap();
    fs::write(
        root.join("docs/manual.md"),
        "[Destination](../target.md#destination)\n[Page](../unreadable.pdf#page=1)\n",
    )
    .unwrap();

    let (result, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "check",
        "--path-prefix",
        "docs",
        "--output-format",
        "json",
    ]);
    assert!(status.success(), "{result}");
    assert_eq!(result["issues"], serde_json::json!([]));
    assert_eq!(result["pdf"]["pages_checked"], 0);
    assert_eq!(
        result["pdf"]["unchecked"][0],
        root.join("unreadable.pdf").to_str().unwrap()
    );
}

#[test]
fn check_allows_overlinks_when_configured() {
    let (_dir, root) = setup_clean_db();
    fs::write(root.join("guide.md"), "# Guide\n").unwrap();
    fs::write(
        root.join("links.md"),
        "[One](guide.md)\n\n[Two](./guide.md)\n",
    )
    .unwrap();

    let args = [
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
    ];
    let (data, status) = run_json(&args);
    assert!(!status.success());
    assert_eq!(issues(&data, "overlink").len(), 1);

    fs::write(root.join(".pkms.toml"), "[check]\nallow_overlinks = true\n").unwrap();
    let (data, status) = run_json(&args);
    assert!(status.success(), "{data}");
    assert!(issues(&data, "overlink").is_empty());

    let (data, status) = run_json(&[args.as_slice(), &["--overlinks"]].concat());
    assert!(!status.success());
    assert_eq!(issues(&data, "overlink").len(), 1);
}

#[cfg(unix)]
#[test]
fn check_resolves_files_directories_and_symlinks_outside_inventory() {
    use std::os::unix::fs::symlink;

    let (_dir, root) = setup_clean_db();
    fs::write(root.join(".pkms.toml"), "ignore_patterns = [\"assets\"]\n").unwrap();
    fs::create_dir(root.join("assets")).unwrap();
    fs::write(root.join("assets/data.rs"), "first\nsecond\n").unwrap();
    fs::write(root.join("assets/guide.md"), "# Guide\n\n## Details\n").unwrap();
    symlink("assets/data.rs", root.join("alias.rs")).unwrap();
    symlink("assets/guide.md", root.join("alias.md")).unwrap();
    symlink("assets/missing.rs", root.join("dangling.rs")).unwrap();
    fs::create_dir(root.join("templates")).unwrap();
    fs::write(
        root.join("templates/landing.md"),
        "[Guide](assets/guide.md#details)\n",
    )
    .unwrap();
    symlink("templates/landing.md", root.join("landing.md")).unwrap();
    fs::write(root.join("links.md"), "[Folder](assets/)\n\n[Alias](alias.rs)\n\n[Guide alias](alias.md#details)\n\n[Dangling](dangling.rs)\n\n[Bad heading](assets/guide.md#unknown)\n").unwrap();
    fs::write(root.join("links.org"), "#+title: Files\n[[file:assets/]]\n[[file:assets/data.rs::2]]\n[[file:assets/data.rs::3]]\n").unwrap();

    let (data, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);
    assert!(!status.success());
    assert!(
        data["inventory_issues"].as_array().unwrap().is_empty(),
        "{data}"
    );
    let broken = issues(&data, "file_link");
    assert_eq!(
        broken[0]["message"],
        "symlink target missing or inaccessible"
    );
    let targets: Vec<_> = broken
        .iter()
        .map(|issue| issue["target"].as_str().unwrap())
        .collect();
    assert_eq!(
        targets,
        [
            "dangling.rs",
            "assets/guide.md#unknown",
            "file:assets/data.rs::3"
        ],
        "{data}"
    );
}

#[test]
fn check_resolves_a_full_org_heading_with_an_uppercase_first_word() {
    let (_dir, root) = setup_clean_db();
    fs::write(
        root.join("guide.org"),
        "#+title: Guide\n\n* API reference guide\n",
    )
    .unwrap();
    fs::write(
        root.join("links.org"),
        "#+title: Links\n\n[[file:guide.org::*API reference guide]]\n",
    )
    .unwrap();

    let (data, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
    ]);
    assert!(status.success(), "{data}");
}

#[test]
fn check_resolves_mdbook_full_file_include_anchors() {
    let (_dir, root) = setup_clean_db();
    fs::create_dir(root.join("chapters")).unwrap();
    fs::write(
        root.join("guide.md"),
        "# Guide\n\n## Build and read\n\n## Preview changes\n",
    )
    .unwrap();
    fs::write(
        root.join("chapters/book.md"),
        "# Book\n\n{{#include ../guide.md}}\n",
    )
    .unwrap();
    fs::write(
        root.join("chapters/example.md"),
        "# Example\n\n```markdown\n{{#include ../guide.md}}\n```\n",
    )
    .unwrap();
    fs::write(
        root.join("chapters/navigation.md"),
        "[Build](book.md#build-and-read)\n\n[Preview](book.md#preview-changes)\n\n[Missing](book.md#absent)\n\n[Fenced](example.md#build-and-read)\n",
    )
    .unwrap();

    let (data, status) = run_json(&[
        "--project",
        root.to_str().unwrap(),
        "--output-format",
        "json",
        "check",
        "--file-links",
        "--overlinks",
    ]);
    assert!(!status.success());
    assert!(issues(&data, "overlink").is_empty(), "{data}");
    let broken = issues(&data, "file_link");
    let targets: Vec<_> = broken
        .iter()
        .map(|issue| issue["target"].as_str().unwrap())
        .collect();
    assert_eq!(
        targets,
        ["book.md#absent", "example.md#build-and-read"],
        "{data}"
    );
}
