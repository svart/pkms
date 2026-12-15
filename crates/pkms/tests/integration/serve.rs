use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};

#[test]
fn test_serve_skips_consecutive_occupied_ports() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let (first, second, port) = (0..100)
        .find_map(|_| {
            let first = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = first.local_addr().ok()?.port();
            let second = TcpListener::bind(("127.0.0.1", port.checked_add(1)?)).ok()?;
            let next = TcpListener::bind(("127.0.0.1", port.checked_add(2)?)).ok()?;
            drop(next);
            Some((first, second, port))
        })
        .expect("could not reserve consecutive ports for the fixture");
    let mut child = Command::new(pkms_binary())
        .arg("--project")
        .arg(&root)
        .args([
            "serve",
            "--port",
            &port.to_string(),
            "--output-format",
            "ndjson",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let _ = child.kill();
    child.wait().unwrap();
    drop((first, second));

    let event: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(event["port"], port + 2);
    assert_eq!(
        event["url"],
        format!("http://127.0.0.1:{}/workspace/graph", port + 2)
    );
}

#[test]
fn test_serve_renders_initial_note_and_linked_note() {
    let _server_guard = lock_server_test();
    let (_dir, root) = setup_db();
    let config_home = setup_test_config_home();
    let mut child = Command::new(pkms_binary())
        .args([
            "--project",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
    let note_b = file_query("project", "roam/common/20220101000001-note_b.org");
    assert!(response.contains(&format!("href=\"/{note_b}\"")));
    assert!(response.contains("id=\"note-preview\""));

    let favicon = http_get(host_port, "/favicon.svg");
    assert!(favicon.contains("HTTP/1.1 200 OK"));
    assert!(favicon.contains("Content-Type: image/svg+xml"));
    assert!(favicon.contains("aria-label=\"pkms\""));
    assert!(favicon.contains("fill=\"#f0c85a\""));

    let linked = http_get(host_port, &format!("/{note_b}"));
    assert!(linked.contains("<h1>Note B</h1>"));
    assert!(linked.contains("<summary>Backlinks</summary>"));
    assert!(linked.contains(&format!("href=\"/{path}\"")));
    assert!(linked.contains("Note A"));

    let preview = http_get(host_port, &format!("/preview{note_b}"));
    assert!(preview.contains("HTTP/1.1 200 OK"));
    assert!(preview.contains("<article class=\"note-body note-preview-body\">"));
    let note_c = file_query("project", "roam/common/20220101000002-note_c.org");
    assert!(preview.contains(&format!("href=\"/{note_c}\"")));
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
    let note_b = file_query("db", "roam/b.org");
    assert!(response.contains(&format!("href=\"/{note_b}#h-8\"")));

    let linked_by_heading = http_get(host_port, &format!("/{note_b}&line=8"));
    assert!(linked_by_heading.contains("<h1>Note B</h1>"));
    assert!(linked_by_heading.contains("<h2 id=\"h-8\">Target Section</h2>"));

    let preview = http_get(host_port, &format!("/preview{note_b}&line=8"));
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            "roam/common/20220101000000-note_a.org",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            &target,
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
    std::fs::write(root.join("private.md"), "# Project content\n").unwrap();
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            markdown_path.to_str().unwrap(),
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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

    let other_file = http_get(host_port, "/?file=private.md");
    assert!(other_file.contains("HTTP/1.1 404 Not Found"));
    assert!(!other_file.contains("Project content"));
    let workspace = http_get(host_port, "/workspace/sources");
    assert!(workspace.contains("HTTP/1.1 404 Not Found"));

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
            "--project",
            db.path().to_str().unwrap(),
            "serve",
            org_path.to_str().unwrap(),
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
            "--project",
            root.to_str().unwrap(),
            "--output-format",
            "ndjson",
            "serve",
            "Note A",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            "Alpha",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("HOME", home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
        &asset_path("project", "roam/a.org", "file:linked.txt"),
    );
    assert!(linked_file.contains("HTTP/1.1 200 OK"));
    assert!(linked_file.contains("linked file"));

    let linked_attachment = http_get(
        host_port,
        &asset_path("project", "roam/a.org", "attachment:attach.txt"),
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
            &asset_path("project", "roam/a.org", &format!("file:{rejected_target}")),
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            "Alpha",
            "--port",
            "0",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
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
    let asset = asset_path("project", "roam/a.org", "attachment:heading.png");
    assert!(page.contains(&asset.replace('&', "&amp;")));

    let attachment = http_get(host_port, &asset);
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
            "--project",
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
        .env_remove("PKMS_PROJECT_ROOT")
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
            "--project",
            root.to_str().unwrap(),
            "serve",
            "Note A",
            "--port",
            "0",
            "--open",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PATH", empty_bin.path())
        .env_remove("PKMS_PROJECT_ROOT")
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

pub(super) fn http_get(host_port: &str, path: &str) -> String {
    String::from_utf8(http_get_bytes(host_port, path)).expect("serve response should be utf-8")
}

fn http_get_bytes(host_port: &str, path: &str) -> Vec<u8> {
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
    response
}

fn file_query(source: &str, path: &str) -> String {
    format!("?file={}", percent_encode(&format!("{source}:{path}")))
}

fn asset_path(source: &str, path: &str, target: &str) -> String {
    format!(
        "/project-asset{}&target={}",
        file_query(source, path),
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
    std::fs::write(
        root.join("manual.md"),
        "# Manual\n\n## Revision\n\n[Research](navigation-fixture.org#h-4)\n",
    )
    .unwrap();
    std::fs::write(
        root.join("smart-case.org"),
        ":PROPERTIES:\n:ROAM_ALIASES: \"Release Notes\"\n:END:\n#+title: Révision Guide\n#+filetags: :LabNotes:\n\n* Révision checklist\nLabTools and labtools.\n",
    )
    .unwrap();
    let mut get = Command::new(pkms_binary());
    configure_test_command(&mut get, config_home.path());
    let resolved = get
        .arg("--project")
        .arg(&root)
        .args(["get", "manual.md#revision", "--output-format", "json"])
        .output()
        .unwrap();
    assert!(
        resolved.status.success(),
        "{}",
        String::from_utf8_lossy(&resolved.stdout)
    );
    let target: serde_json::Value = serde_json::from_slice(&resolved.stdout).unwrap();
    assert_eq!(target["ref"], "project:manual.md#revision");
    let mut child = Command::new(pkms_binary())
        .args(["--project", root.to_str().unwrap(), "serve", "--port", "0"])
        .env("XDG_CONFIG_HOME", config_home.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut startup = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut startup)
        .unwrap();

    let result = std::panic::catch_unwind(|| {
        let address = startup.trim().strip_prefix("Serving http://").unwrap();
        let (host, path) = address.split_once('/').unwrap();
        assert_eq!(path, "workspace/graph");
        let home = http_get(host, "/");
        assert!(home.contains("class=\"workspace-home\""));
        assert!(!home.contains("/workspace/d3-force.js"));
        let graph_page = http_get(host, &format!("/{path}"));
        assert!(graph_page.contains("class=\"graph-canvas\""));
        assert!(!graph_page.contains("Find a node"));
        let engine = http_get(host, "/workspace/d3-force.js");
        assert!(engine.contains("Content-Type: text/javascript"));
        assert!(engine.contains("d3-force-3d 3.0.2"));
        let renderer = http_get(host, "/workspace/graph-renderer.js");
        assert!(renderer.contains("Content-Type: text/javascript"));
        let layout = http_get_bytes(host, "/workspace/graph-layout.wasm");
        let header_end = layout.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let headers = std::str::from_utf8(&layout[..header_end]).unwrap();
        assert!(headers.contains("Content-Type: application/wasm"));
        assert!(layout[header_end + 4..].starts_with(b"\0asm\x01\0\0\0"));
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
        let search = |path: &str| {
            let response = http_get(host, path);
            serde_json::from_str::<Vec<serde_json::Value>>(
                response.split_once("\r\n\r\n").unwrap().1,
            )
            .unwrap()
        };
        for (lowercase, exact_case, wrong_case, title) in [
            (
                "title:révision guide",
                "title:Révision Guide",
                "title:Révision guide",
                "Révision Guide",
            ),
            (
                "title:release notes",
                "title:Release Notes",
                "title:Release notes",
                "Révision Guide",
            ),
            (
                "heading:révision",
                "heading:Révision",
                "heading:RÉVISION",
                "Révision checklist",
            ),
        ] {
            for query in [lowercase, exact_case] {
                assert_eq!(
                    search(&format!("/workspace/search?q={}", percent_encode(query)))[0]["title"],
                    title,
                );
            }
            assert!(
                search(&format!(
                    "/workspace/search?q={}",
                    percent_encode(wrong_case)
                ))
                .is_empty(),
                "{wrong_case}",
            );
        }
        let tags = search("/workspace/search?q=LabN&scope=Tags");
        assert_eq!(tags[0]["title"], "#LabNotes");
        assert!(search("/workspace/search?q=Labn&scope=Tags").is_empty());
        assert_eq!(
            search("/workspace/search?q=%23labnotes&scope=Note")[0]["title"],
            "Révision Guide"
        );
        assert_eq!(
            search("/workspace/search?q=%23LabNotes&scope=Note")[0]["title"],
            "Révision Guide"
        );
        assert!(search("/workspace/search?q=%23Labnotes&scope=Note").is_empty());
        let text = search("/workspace/search?q=text:%22LabTools%22");
        let marked: Vec<_> = text[0]["excerpt"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["matched"] == true)
            .map(|part| part["text"].as_str().unwrap())
            .collect();
        assert_eq!(marked, ["LabTools"]);
        assert!(search("/workspace/search?q=text:Labtools").is_empty());

        let matches = search("/workspace/search?q=BBBBBBBB-BBBB-4BBB-BBBB-BBBBBBBBBBBB");
        assert!(!matches.is_empty(), "Expected an exact note ID match");
        assert_eq!(matches[0]["kind"], "Note");
        assert_eq!(matches[0]["title"], "Note B");
        let note_reader = http_get(host, matches[0]["href"].as_str().unwrap());
        assert!(note_reader.contains("<h1>Note B</h1>"));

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

        let manual_query = file_query("project", "manual.md");
        let markdown = http_get(host, &format!("/{manual_query}"));
        assert!(markdown.contains("id=\"revision\""));
        assert!(markdown.contains("Research"));
        assert!(reader.contains(&format!("href=\"/{manual_query}\"")));
        let graph = http_get(host, "/workspace/graph-data");
        assert!(graph.contains("project:manual.md"));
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

#[test]
fn test_serve_project_documents_and_citations() {
    let _server_guard = lock_server_test();
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |path, text| std::fs::write(root.join(path), text).unwrap();
    for dir in ["docs", ".hidden", "build"] {
        std::fs::create_dir(root.join(dir)).unwrap();
    }
    write(".gitignore", "excluded.md\n");
    write("excluded.md", "# Excluded");
    write(".hidden/hidden.md", "# Hidden");
    write("build/output.md", "# Generated output");
    write(
        "README.md",
        "# Guide\n\n[Org section](docs/section.org#find-me)\n\n[History](docs/history.md#2024)\n\n[Release][release]\n\n[PDF](docs/paper.pdf#page=5)\n\n[Missing](docs/missing.org)\n\n[Ignored](excluded.md)\n\n[Escape](docs/escape.pdf)\n\n[release]: docs/history.md#stable-release\n",
    );
    write(
        "docs/section.org",
        "#+title: Nested project section\n\n:KEY: lookup\n\n* Find me\n:PROPERTIES:\n:CUSTOM_ID: find-me\n:ID: section-id\n:END:\n\n[[file:../README.md#guide][Back]]\n[[file:paper.pdf::7][Page seven]]\n[[file:second.org::/\\^No matches/][Missing regex]]\n[[file:section.org::3][Preamble line]]\n[[file:section.org::/^:KEY: lookup$/][Exact property]]\n",
    );
    write(
        "docs/second.org",
        ":PROPERTIES:\n:ID: publication-id\n:ROAM_ALIASES: periodical\n:END:\n#+title: Other publication\n#+filetags: :reference:\n\n[[id:section-id][Cross-ID]]\n",
    );
    write(
        "docs/history.md",
        "# History\n\n## 2024\n\nStart here\n\n## Stable `release` {#stable-release}\n",
    );
    write("docs/paper.pdf", "%PDF-1.0\n");
    write("docs/paper.tex", "start\n\\cite{section}\n<unsafe>\n");
    write("docs/explainer.html", "<script>unsafe()</script>\n");
    let external = outside.path().join("escape.pdf");
    std::fs::write(&external, "%PDF outside").unwrap();
    let explicit = format!("file:{}", external.display());
    let external_note = format!("#+title: External\n[[{explicit}][Outside]]\n");
    write("docs/external.org", &external_note);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.path().join("escape.pdf"),
            root.join("docs/escape.pdf"),
        )
        .unwrap();
        std::os::unix::fs::symlink("docs/section.org", root.join("ALIAS.org")).unwrap();
        std::os::unix::fs::symlink("docs", root.join("alias-dir")).unwrap();
    }
    write(
        ".pkms-graph.json",
        r#"{
            "version": 1,
            "documents": [
                {"path":"docs/paper.tex","title":"Manuscript"},
                {"path":"docs/explainer.html","title":"Explainer source"},
                {"path":"docs/second.org","bibliography_only":true}
            ],
            "edges": [
                {"kind":"citation","source":"docs/paper.tex","target":"docs/section.org",
                 "evidence":{"path":"docs/paper.tex","line":2,"text":"<citation occurrence>"}},
                {"kind":"bibliography","source":"README.md","target":"docs/section.org"},
                {"kind":"bibliography","source":"docs/section.org","target":"docs/second.org",
                 "evidence":{"path":"docs/section.org","line":3,"text":"Bibliography item"}}
            ]
        }"#,
    );
    let mut child = Command::new(pkms_binary())
        .current_dir(root)
        .args(["--project", ".", "serve", "./README.md", "--port", "0"])
        .env("XDG_CONFIG_HOME", root)
        .env_remove("PKMS_PROJECT_ROOT")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut startup = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut startup)
        .unwrap();

    let result = std::panic::catch_unwind(|| {
        let address = startup.trim().strip_prefix("Serving http://").unwrap();
        let (host, path) = address.split_once('/').unwrap();
        assert_eq!(path, "?file=project%3AREADME.md");
        let index = http_get(host, "/?file=project%3AREADME.md");
        assert!(index.contains("href=\"/?file=project%3Adocs%2Fsection.org#h-5\""));
        assert!(index.contains("href=\"/?file=project%3Adocs%2Fhistory.md#h-3\""));
        assert!(index.contains("href=\"/?file=project%3Adocs%2Fhistory.md#h-7\""));
        let history = http_get(host, "/?file=project%3Adocs%2Fhistory.md");
        assert!(history.contains("<h2 id=\"h-7\">Stable <code>release</code></h2>"));
        assert!(history.contains("id=\"stable-release\""));
        assert!(history.contains("id=\"2024\""));
        assert!(index.contains("target=docs%2Fpaper.pdf%23page%3D5#page=5"));
        assert!(index.contains("data-current-graph"));
        let section = http_get(host, "/?file=project%3Adocs%2Fsection.org");
        assert!(section.contains("<summary>Backlinks</summary>"));
        assert!(section.contains("href=\"/?file=project%3AREADME.md#h-1\""));
        assert!(section.contains("href=\"/?file=project%3Adocs%2Fpaper.tex#h-2\""));
        assert!(section.contains("target=file%3Apaper.pdf%3A%3A7#page=7"));
        assert!(section.contains("href=\"/?file=project%3Adocs%2Fsection.org#h-3\""));
        assert!(section.contains("id=\"h-3\" class=\"project-line-anchor\""));
        assert!(section.contains("&lt;citation occurrence&gt;"));
        assert!(section.contains("Bibliography item"));
        let publication = http_get(host, "/?file=project%3Adocs%2Fsecond.org");
        assert!(publication.contains("href=\"/?file=project%3Adocs%2Fsection.org#h-5\""));
        assert!(publication.contains("class=\"uuid\">publication-id"));
        assert!(publication.contains("class=\"tag-list note-tags\""));
        assert!(publication.contains("id=\"note-preview\""));
        let preview = http_get(host, "/preview?file=project%3Adocs%2Fsection.org&line=5");
        assert!(preview.contains("HTTP/1.1 200 OK"));
        assert!(preview.contains("<h1>Find me</h1>"));
        assert!(preview.contains("Page seven"));
        assert!(!preview.contains("Nested project section"));
        assert!(!preview.contains("<html"));

        let manuscript = http_get(host, "/?file=project%3Adocs%2Fpaper.tex");
        assert!(manuscript.contains("<span id=\"h-2\">\\cite{section}</span>"));
        assert!(manuscript.contains("&lt;unsafe&gt;"));
        let explainer = http_get(host, "/?file=project%3Adocs%2Fexplainer.html");
        assert!(explainer.contains("&lt;script&gt;unsafe()&lt;/script&gt;"));
        #[cfg(unix)]
        {
            assert!(
                http_get(host, "/?file=project%3AALIAS.org").contains("Nested project section")
            );
            assert!(
                http_get(host, "/?file=project%3Aalias-dir%2Fsection.org")
                    .contains("Nested project section")
            );
        }

        let pdf = http_get(
            host,
            "/project-asset?file=project%3Adocs%2Fsection.org&target=file%3Apaper.pdf%3A%3A7",
        );
        assert!(pdf.contains("Content-Type: application/pdf"));
        for path in [
            "/?file=project%3Aexcluded.md",
            "/?file=project%3A.hidden%2Fhidden.md",
            "/?file=project%3A..%2Foutside.md",
            "/preview?file=project%3A..%2Foutside.md",
            "/project-asset?file=project%3AREADME.md&target=docs%2Fescape.pdf",
            "/project-asset?file=project%3AREADME.md&target=.pkms-graph.json",
            "/markdown-asset?file=project%3AREADME.md&target=docs%2Fpaper.pdf%23page%3D5",
        ] {
            assert!(http_get(host, path).contains("404 Not Found"), "{path}");
        }
        let diagnostics = http_get(host, "/workspace/project-diagnostics");
        assert!(diagnostics.contains("docs/missing.org"));
        assert!(diagnostics.contains(&explicit));
        let target = percent_encode(&explicit);
        let external = http_get(
            host,
            &format!("/project-asset?file=project%3Adocs%2Fexternal.org&target={target}"),
        );
        assert!(external.contains("404 Not Found"));
        assert!(diagnostics.contains("file is outside the visible document inventory"));
        assert!(!diagnostics.contains("lookup"));
        let graph = http_get(host, "/workspace/graph-data");
        assert!(graph.contains("\"id\":\"project:docs/section.org\""));
        assert!(graph.contains("\"bibliography_only\":true"));
        assert!(graph.contains("\"id\":\"project:docs/section.org#h-5\""));
        assert!(graph.contains("\"parent\":\"project:docs/section.org\""));

        assert!(graph.contains("\"kind\":\"citation\""));
        assert!(graph.contains("\"kind\":\"bibliography\""));
        let graph: serde_json::Value =
            serde_json::from_str(graph.split_once("\r\n\r\n").unwrap().1).unwrap();
        let nodes = graph["nodes"].as_array().unwrap();
        let index = |id| nodes.iter().position(|node| node["id"] == id).unwrap();
        let kinds = graph["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edge| {
                edge["source"] == index("project:README.md")
                    && edge["target"] == index("project:docs/section.org")
            })
            .map(|edge| edge["kind"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(kinds, ["link", "bibliography"]);
        let graph = graph.to_string();
        assert!(!graph.contains("excluded.md"));
        assert!(!graph.contains("build/output.md"));
        let org_metadata = http_get(host, "/workspace/search?q=%23reference%20periodical");
        assert!(org_metadata.contains("Other publication"));
        let search = http_get(host, "/workspace/search?q=find%20me&scope=Heading");
        assert!(search.contains("file=project%3Adocs%2Fsection.org&line=5&generation="));
        let context = http_get(
            host,
            "/workspace/context?file=project%3Adocs%2Fsection.org&line=5",
        );
        assert!(context.contains("Page seven"));

        write(
            "new.md",
            "# Added in this generation\n\n[Section](docs/section.org#find-me)\n",
        );
        let emitted = (0..30).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            http_get(host, "/workspace/graph-data").contains("Added in this generation")
        });
        assert!(emitted, "Project watcher did not publish the new document");
        let updated = http_get(host, "/?file=project%3Adocs%2Fsection.org");
        assert!(updated.contains("href=\"/?file=project%3Anew.md\""));
    });
    let _ = child.kill();
    let _ = child.wait();
    result.unwrap();
}

#[test]
fn test_serve_project_requires_loopback() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let result = Command::new(pkms_binary())
        .arg("--project")
        .arg(root)
        .args(["serve", "--host", "0.0.0.0", "--port", "0"])
        .env("XDG_CONFIG_HOME", root)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("Project viewing requires a loopback bind")
    );
}
