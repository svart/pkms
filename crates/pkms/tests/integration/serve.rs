use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

#[test]
fn test_serve_renders_initial_note_and_linked_note() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();

    let response = http_get(host_port, &format!("/{path}"));
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("<h1>Note A</h1>"));
    assert!(
        response
            .contains("<div class=\"note-panels\">\n<details class=\"side-panel contents-panel\">")
    );
    assert!(response.contains("<details class=\"side-panel backlinks-panel\">"));
    assert!(response.contains("class=\"theme-toggle workspace-icon\" aria-label=\"Theme\""));
    assert!(response.contains("<path class=\"theme-moon\""));
    assert!(response.contains("<g class=\"theme-sun\">"));
    assert!(response.contains("<link rel=\"icon\" href=\"/favicon.svg\" type=\"image/svg+xml\">"));
    assert!(response.contains("id=\"note-preview\""));
    assert!(response.contains("href=\"/?id=bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb\""));
    assert!(response.contains("data-preview-id=\"bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb\""));

    let favicon = http_get(host_port, "/favicon.svg");
    assert!(favicon.contains("HTTP/1.1 200 OK"));
    assert!(favicon.contains("Content-Type: image/svg+xml"));
    assert!(favicon.contains("aria-label=\"pkms\""));
    assert!(favicon.contains("fill=\"#f0c85a\""));

    let linked = http_get(host_port, "/?id=bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb");
    assert!(linked.contains("<h1>Note B</h1>"));
    assert!(linked.contains("<summary>Backlinks</summary>"));
    assert!(linked.contains("href=\"/?id=aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa\""));
    assert!(linked.contains("Note A"));

    let preview = http_get(
        host_port,
        "/preview?id=bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb",
    );
    assert!(preview.contains("HTTP/1.1 200 OK"));
    assert!(preview.contains("<article class=\"note-body note-preview-body\">"));
    assert!(preview.contains("href=\"/?id=cccccccc-cccc-4ccc-cccc-cccccccccccc\""));
    assert!(preview.contains("data-preview-id=\"cccccccc-cccc-4ccc-cccc-cccccccccccc\""));
    assert!(!preview.contains("contents-panel"));
    assert!(!preview.contains("backlinks-panel"));
    assert!(!preview.contains("<html"));

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_heading_id_link_anchors_and_preview_block() {
    let _server_guard = lock_server_test();
    let db = TestDb::clean()
        .note_with_content(
            "a.org",
            r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Note A

[[id:dddddddd-dddd-4ddd-8ddd-dddddddddddd][Target section]]
"#,
        )
        .note_with_content(
            "b.org",
            r#":PROPERTIES:
:ID:       bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb
:END:
#+title: Note B

* Before
Before body.
* Target Section
:PROPERTIES:
:ID:       dddddddd-dddd-4ddd-8ddd-dddddddddddd
:END:
Target body.
** Target Child
Child body.
* Sibling
Sibling body.
"#,
        );
    let (_dir, root) = db.into_parts();
    let config_home = setup_test_config_home();
    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();

    let response = http_get(host_port, &format!("/{path}"));
    assert!(response.contains(
        "href=\"/?id=bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb#h-8\" data-preview-id=\"dddddddd-dddd-4ddd-8ddd-dddddddddddd\""
    ));

    let linked_by_heading_id = http_get(host_port, "/?id=dddddddd-dddd-4ddd-8ddd-dddddddddddd");
    assert!(linked_by_heading_id.contains("<h1>Note B</h1>"));
    assert!(linked_by_heading_id.contains("<h2 id=\"h-8\">Target Section</h2>"));

    let preview = http_get(
        host_port,
        "/preview?id=dddddddd-dddd-4ddd-8ddd-dddddddddddd",
    );
    assert!(preview.contains("HTTP/1.1 200 OK"));
    assert!(preview.contains("<h1>Target Section</h1>"));
    assert!(preview.contains("<h2 id=\"h-1\">Target Section</h2>"));
    assert!(preview.contains("Target body."));
    assert!(preview.contains("<h3 id=\"h-6\">Target Child</h3>"));
    assert!(preview.contains("Child body."));
    assert!(!preview.contains("<h1>Note B</h1>"));
    assert!(!preview.contains("Before body."));
    assert!(!preview.contains("Sibling body."));

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_accepts_db_relative_note_path() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "roam/common/20220101000000-note_a.org",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_accepts_cwd_relative_note_path() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let parent = root.parent().unwrap();
    let target = root.file_name().unwrap().to_string_lossy().to_string()
        + "/roam/common/20220101000000-note_a.org";
    let mut child = Command::new(pkms_binary())
        .current_dir(parent)
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            &target,
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_renders_markdown_without_org_only_ui() {
    let _server_guard = lock_server_test();
    let db = tempfile::tempdir().unwrap();
    let root = db.path().to_path_buf();
    let files = tempfile::tempdir().unwrap();
    let config_home = setup_test_config_home();
    let docs = files.path().join("docs");
    std::fs::create_dir_all(docs.join("assets")).unwrap();
    let markdown_path = docs.join("guide.md");
    let relative_image_path = docs.join("assets/relative image.svg");
    let absolute_file_path = files.path().join("absolute.txt");
    let undeclared_path = docs.join("undeclared.txt");
    std::fs::write(&relative_image_path, "<svg>relative image</svg>").unwrap();
    std::fs::write(&absolute_file_path, "absolute file").unwrap();
    std::fs::write(&undeclared_path, "undeclared file").unwrap();
    std::fs::write(
        &markdown_path,
        format!(
            r#"# Markdown Guide

Intro with **strong text**.

![Relative image](<assets/relative image.svg>)

[Absolute file]({})

## Details

<script>alert("unsafe")</script>

```c++
class ThisIsClass {{}};
```
"#,
            absolute_file_path.display()
        ),
    )
    .unwrap();

    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            markdown_path.to_str().unwrap(),
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();

    let response = http_get(host_port, &format!("/{path}"));
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("<h1 id=\"h-1\">Markdown Guide</h1>"));
    assert!(response.contains("<strong>strong text</strong>"));
    assert!(response.contains("href=\"#h-9\""));
    let markdown_request_path = percent_encode(markdown_path.to_str().unwrap());
    assert!(response.contains(&format!(
        "src=\"/markdown-asset?file={markdown_request_path}&amp;target=assets%2Frelative%20image.svg\" alt=\"Relative image\""
    )));
    assert!(response.contains(&format!(
        "href=\"/markdown-asset?file={markdown_request_path}&amp;target={}\"",
        percent_encode(absolute_file_path.to_str().unwrap())
    )));
    assert!(response.contains(&format!(
        "data-open-url=\"/open?file={}\"",
        percent_encode(markdown_path.canonicalize().unwrap().to_str().unwrap())
    )));
    assert!(response.contains("&lt;script&gt;alert(\"unsafe\")&lt;/script&gt;"));
    assert!(response.contains("<code class=\"language-c++\">"));
    assert!(response.contains("<span class=\"syn-"));
    assert!(response.contains("ThisIsClass"));
    assert!(!response.contains("<details class=\"side-panel backlinks-panel\">"));
    assert!(!response.contains("class=\"uuid\""));
    assert!(!response.contains("id=\"note-preview\""));

    let relative_image = http_get(
        host_port,
        &format!(
            "/markdown-asset?file={markdown_request_path}&target={}",
            percent_encode("assets/relative image.svg")
        ),
    );
    assert!(relative_image.contains("HTTP/1.1 200 OK"));
    assert!(relative_image.contains("Content-Type: image/svg+xml"));
    assert!(relative_image.contains("relative image"));

    let absolute_file = http_get(
        host_port,
        &format!(
            "/markdown-asset?file={markdown_request_path}&target={}",
            percent_encode(absolute_file_path.to_str().unwrap())
        ),
    );
    assert!(absolute_file.contains("HTTP/1.1 200 OK"));
    assert!(absolute_file.contains("absolute file"));

    let undeclared_file = http_get(
        host_port,
        &format!(
            "/markdown-asset?file={markdown_request_path}&target={}",
            percent_encode(undeclared_path.to_str().unwrap())
        ),
    );
    assert!(undeclared_file.contains("HTTP/1.1 404 Not Found"));
    assert!(!undeclared_file.contains("undeclared file"));

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_renders_external_org_without_graph_only_ui() {
    let _server_guard = lock_server_test();
    let db = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let config_home = setup_test_config_home();
    let org_path = files.path().join("external.org");
    std::fs::write(
        &org_path,
        r#":PROPERTIES:
:ID:       dddddddd-dddd-4ddd-8ddd-dddddddddddd
:END:
#+title: External Org

* Section
Body with *bold text*.
"#,
    )
    .unwrap();

    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            db.path().to_str().unwrap(),
            "serve",
            org_path.to_str().unwrap(),
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();

    let response = http_get(host_port, &format!("/{path}"));
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("<h1>External Org</h1>"));
    assert!(response.contains("<h2 id=\"h-6\">Section</h2>"));
    assert!(response.contains("Body with <strong>bold text</strong>."));
    assert!(response.contains("href=\"#h-6\""));
    assert!(response.contains(&format!(
        "data-open-url=\"/open?file={}\"",
        percent_encode(org_path.canonicalize().unwrap().to_str().unwrap())
    )));
    assert!(!response.contains("<details class=\"side-panel backlinks-panel\">"));
    assert!(!response.contains("class=\"uuid\""));
    assert!(!response.contains("dddddddd-dddd-4ddd-8ddd-dddddddddddd"));
    assert!(!response.contains("id=\"note-preview\""));

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_ndjson_startup_emits_single_json_line() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "--output-format",
            "ndjson",
            "serve",
            "Note A",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let value = assert_single_ndjson_object(&["serve", "Note A"], &line);
    assert_eq!(value["uuid"], "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa");
    assert!(value["url"].as_str().unwrap().starts_with("http://"));

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_asset_endpoint_only_serves_linked_note_assets() {
    let _server_guard = lock_server_test();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let home = tempfile::tempdir().unwrap();
    let config_home = setup_test_config_home();
    let roam = root.join("roam");
    let assets = roam.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::create_dir_all(root.join(".attach/aa/aaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa")).unwrap();
    std::fs::write(roam.join("linked.txt"), "linked file").unwrap();
    std::fs::write(
        root.join(".attach/aa/aaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa/attach.txt"),
        "linked attachment",
    )
    .unwrap();
    std::fs::write(roam.join("secret.txt"), "db secret").unwrap();
    std::fs::write(home.path().join("home-secret.txt"), "home secret").unwrap();
    std::fs::write(
        roam.join("a.org"),
        r#":PROPERTIES:
:ID:       aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa
:END:
#+title: Alpha

[[file:linked.txt][Linked file]]
[[attachment:attach.txt][Linked attachment]]
"#,
    )
    .unwrap();

    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "Alpha",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("HOME", home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, _) = rest.split_once('/').unwrap();

    let linked_file = http_get(
        host_port,
        &asset_path("aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa", "file", "linked.txt"),
    );
    assert!(linked_file.contains("HTTP/1.1 200 OK"));
    assert!(linked_file.contains("linked file"));

    let linked_attachment = http_get(
        host_port,
        &asset_path(
            "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa",
            "attachment",
            "attach.txt",
        ),
    );
    assert!(linked_attachment.contains("HTTP/1.1 200 OK"));
    assert!(linked_attachment.contains("linked attachment"));

    for rejected_target in [
        home.path()
            .join("home-secret.txt")
            .to_string_lossy()
            .to_string(),
        roam.join("secret.txt").to_string_lossy().to_string(),
        "assets/../secret.txt".to_string(),
    ] {
        let response = http_get(
            host_port,
            &asset_path(
                "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa",
                "file",
                &rejected_target,
            ),
        );
        assert!(
            response.contains("HTTP/1.1 404 Not Found"),
            "unexpected response for {rejected_target}:\n{response}"
        );
        assert!(!response.contains("secret"));
    }

    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn test_serve_heading_scoped_attachment() {
    let _server_guard = lock_server_test();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let config_home = setup_test_config_home();
    let roam = root.join("roam");
    let note_uuid = "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
    let heading_uuid = "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb";
    let attachment_dir = root
        .join(".attach")
        .join(&heading_uuid[..2])
        .join(&heading_uuid[2..]);
    std::fs::create_dir_all(&roam).unwrap();
    std::fs::create_dir_all(&attachment_dir).unwrap();
    std::fs::write(attachment_dir.join("heading.png"), "heading attachment").unwrap();
    std::fs::write(
        roam.join("a.org"),
        format!(
            r#":PROPERTIES:
:ID:       {note_uuid}
:END:
#+title: Alpha

* Attached image
:PROPERTIES:
:ID:       {heading_uuid}
:END:

[[attachment:heading.png]]
"#
        ),
    )
    .unwrap();

    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "Alpha",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let url = line
        .trim()
        .strip_prefix("Serving ")
        .expect("serve startup URL");
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();

    let page = http_get(host_port, &format!("/{path}"));
    assert!(page.contains(&format!(
        "/asset?note={heading_uuid}&amp;kind=attachment&amp;target=heading.png"
    )));

    let attachment = http_get(
        host_port,
        &asset_path(heading_uuid, "attachment", "heading.png"),
    );
    assert!(attachment.contains("HTTP/1.1 200 OK"));
    assert!(attachment.contains("heading attachment"));

    child.kill().unwrap();
    let _ = child.wait();
}

#[cfg(not(target_os = "windows"))]
#[test]
fn test_serve_open_flag_opens_startup_url_in_browser() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let bin_dir = tempfile::tempdir().unwrap();
    let marker = bin_dir.path().join("opened-url.txt");
    write_fake_browser_opener(bin_dir.path());

    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
            "--open",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PATH", bin_dir.path())
        .env("PKMS_TEST_BROWSER_MARKER", &marker)
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap().to_string();

    let opened = wait_for_browser_marker(&marker);
    assert_eq!(opened, url);

    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();
    let response = http_get(host_port, &format!("/{path}"));
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("<h1>Note A</h1>"));

    child.kill().unwrap();
    let _ = child.wait();
}

#[cfg(not(target_os = "windows"))]
#[test]
fn test_serve_open_flag_without_browser_opener_keeps_serving() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let empty_bin = tempfile::tempdir().unwrap();

    let mut child = Command::new(pkms_binary())
        .args([
            "--db",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
            "--open",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PATH", empty_bin.path())
        .env_remove("PKMS_DB_ROOT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn pkms serve");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("Serving http://"),
        "unexpected line: {line}"
    );
    let url = line.trim().strip_prefix("Serving ").unwrap();
    let (_, rest) = url.split_once("://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();

    let response = http_get(host_port, &format!("/{path}"));
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("<h1>Note A</h1>"));

    child.kill().unwrap();
    let _ = child.wait();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(
        stderr.contains("Failed to open browser"),
        "unexpected stderr: {stderr}"
    );
}

#[cfg(not(target_os = "windows"))]
fn write_fake_browser_opener(bin_dir: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;

    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let path = bin_dir.join(opener);
    std::fs::write(
        &path,
        "#!/bin/sh\nprintf '%s\\n' \"$1\" > \"$PKMS_TEST_BROWSER_MARKER\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(target_os = "windows"))]
fn wait_for_browser_marker(marker: &std::path::Path) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Ok(content) = std::fs::read_to_string(marker) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "browser opener never wrote {}",
            marker.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

fn http_get(host_port: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(host_port).unwrap();
    let write_result = write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n"
    );
    if let Err(err) = write_result {
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
    }
    let mut response = Vec::new();
    if let Err(err) = stream.read_to_end(&mut response) {
        assert_eq!(err.kind(), std::io::ErrorKind::ConnectionReset);
    }
    assert_complete_http_response(&response, path);
    String::from_utf8(response).expect("serve response should be utf-8")
}

fn asset_path(note_uuid: &str, kind: &str, target: &str) -> String {
    format!(
        "/asset?note={}&kind={}&target={}",
        percent_encode(note_uuid),
        percent_encode(kind),
        percent_encode(target)
    )
}

fn percent_encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

fn assert_complete_http_response(response: &[u8], path: &str) {
    let header_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4)
        .unwrap_or_else(|| panic!("incomplete HTTP headers for {path}"));
    let headers = std::str::from_utf8(&response[..header_end])
        .unwrap_or_else(|_| panic!("HTTP headers should be utf-8 for {path}"));
    let content_len = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or_else(|| panic!("missing Content-Length header for {path}"));
    let body_len = response.len() - header_end;
    assert!(
        body_len >= content_len,
        "partial HTTP response body for {path}: expected {content_len} bytes, got {body_len}"
    );
}

#[test]
fn test_serve_workspace_search_graph_and_refresh() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    std::fs::write(
        root.join("navigation-fixture.org"),
        "#+title: Research log\n#+filetags: :net:\n\n* Tunnels :experiment:\nThe echolocation mechanism uses cyclic buffers.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("filters.org"),
        "#+title: Search fixture\n\n* The eager engineer checks filters that read\n\n** The engine checks filters that read\nThe engine checks\nfilters that *read*.\n\nThe engine checks filters that read again.\n\n* Split paragraphs\nThe engine checks.\n\nFilters that read.\n",
    )
    .unwrap();
    let mut child = Command::new(pkms_binary())
        .args(["--db", root.to_str().unwrap(), "serve", "--port", "0"])
        .env("XDG_CONFIG_HOME", config_home.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut startup = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut startup)
        .unwrap();

    let result = std::panic::catch_unwind(|| {
        let host = startup
            .trim()
            .strip_prefix("Serving http://")
            .unwrap()
            .trim_end_matches('/');
        let home = http_get(host, "/");
        assert!(home.contains("class=\"workspace-home\""));
        assert!(!home.contains("/workspace/d3-force.js"));
        let graph_page = http_get(host, "/workspace/graph");
        assert!(graph_page.contains("class=\"graph-canvas\""));
        assert!(!graph_page.contains("Find a node"));
        let engine = http_get(host, "/workspace/d3-force.js");
        assert!(engine.contains("Content-Type: text/javascript"));
        assert!(engine.contains("d3-force-3d 3.0.2"));
        let search = http_get(
            host,
            "/workspace/search?q=%23net%20%23experiment%20text%3Aecholocaiton",
        );
        let matches: serde_json::Value =
            serde_json::from_str(search.split_once("\r\n\r\n").unwrap().1).unwrap();
        let result = &matches[0];
        assert_eq!(result["kind"], "Text");
        assert_eq!(result["title"], "Tunnels");
        assert!(
            result["excerpt"]
                .as_array()
                .unwrap()
                .iter()
                .any(|part| { part["matched"] == true && part["text"] == "echolocation" })
        );
        let href = result["href"].as_str().unwrap().split('#').next().unwrap();
        let reader = http_get(host, href);
        assert!(reader.contains("The echolocation mechanism"));
        assert!(reader.contains("aria-label=\"Open in Emacs\""));
        assert!(reader.contains("data-section=\"h-4\""));

        let phrase = "/workspace/search?q=the%20engine%20checks%20filters%20that%20read";
        let search = |path| {
            let response = http_get(host, path);
            serde_json::from_str::<Vec<serde_json::Value>>(
                response.split_once("\r\n\r\n").unwrap().1,
            )
            .unwrap()
        };
        let matches = search(phrase);
        assert_eq!(matches.len(), 1, "{matches:?}");
        assert_eq!(matches[0]["kind"], "Heading");
        assert_eq!(matches[0]["level"], 2);
        assert!(
            matches[0]["excerpt"]
                .as_array()
                .unwrap()
                .iter()
                .any(|part| { part["matched"] == true && part["text"] == "read" })
        );
        let text = search(&format!("{phrase}&scope=Text"));
        assert_eq!(text.len(), 1, "{text:?}");
        assert_eq!(text[0]["href"], matches[0]["href"]);
        let href = matches[0]["href"].as_str().unwrap();
        let query = href.split_once('?').unwrap().1.split('#').next().unwrap();
        let context = http_get(host, &format!("/workspace/context?{query}"));
        assert!(context.contains("<strong>read</strong>"));
        assert!(!context.contains("Split paragraphs"));

        let graph = http_get(
            host,
            "/workspace/graph-data?focus=aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa",
        );
        assert!(graph.contains("Note A"));
        assert!(graph.contains("Note B"));
        assert!(graph.contains("\"edges\":["));

        let refresh = |origin: &str| {
            let mut stream = TcpStream::connect(host).unwrap();
            write!(stream, "POST /workspace/refresh HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Length: 0\r\n\r\n").unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        };
        assert!(refresh("http://elsewhere.invalid").contains("403 Forbidden"));
        std::fs::write(
            root.join("navigation-fixture.org"),
            "#+title: Research log\n\n* New location\nNewly indexed phrase.\n",
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !http_get(host, "/workspace/search?q=Newly%20indexed").contains("New location") {
            assert!(
                std::time::Instant::now() < deadline,
                "live note update timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(http_get(host, href).contains("data-stale=\"true\""));
    });
    child.kill().unwrap();
    child.wait().unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}
