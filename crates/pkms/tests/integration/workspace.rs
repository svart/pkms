use super::{configure_test_command, pkms_binary, write_file};
use serde_json::Value;
use std::{fs, process::Command};

#[cfg(unix)]
#[test]
fn workspace_links_use_local_configs_and_visit_each_directory_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["config", "notes", "phd", "all-scenario"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    fs::create_dir_all(root.join("all-scenario/nested/.git")).unwrap();
    fs::write(
        root.join("config/pkms.toml"),
        r#"default_project = "../notes""#,
    )
    .unwrap();
    fs::write(
        root.join("notes/.pkms.toml"),
        "ignore_patterns = [\"ignored-*\"]\n[links]\nphd = \"../phd\"\nall-scenario = \"../all-scenario\"\n",
    )
    .unwrap();
    fs::write(
        root.join("phd/.pkms.toml"),
        "[links]\npkms = \"~/notes\"\nproject-alias = \"../alias\"\n[rag]\nmode = \"bm25\"\n",
    )
    .unwrap();
    fs::write(
        root.join("all-scenario/.pkms.toml"),
        "[rag]\nmode = \"bm25\"\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(root.join("all-scenario"), root.join("alias")).unwrap();
    for name in ["notes", "phd", "all-scenario"] {
        fs::write(
            root.join(name).join("result.org"),
            format!("#+title: Shared result from {name}\n"),
        )
        .unwrap();
    }

    let run = |cwd: &str, args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, &root.join("config"));
        let output = command
            .current_dir(root.join(cwd))
            .env("HOME", root)
            .args(args)
            .args(["--output-format", "json"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    let info = run("notes", &["info"]);
    assert_eq!(info["home"], "notes");
    assert_eq!(info["sources"].as_array().unwrap().len(), 3);
    let info = run("phd", &["info"]);
    assert_eq!(info["home"], "phd");
    assert_eq!(
        info["sources"][2]["root"],
        root.join("all-scenario").to_str().unwrap()
    );
    assert_eq!(info["sources"].as_array().unwrap().len(), 3);
    let info = run("all-scenario/nested", &["info"]);
    assert_eq!(info["home"], "all-scenario");
    assert_eq!(info["sources"].as_array().unwrap().len(), 1);
    let info = run("phd", &["--project", "../notes", "info"]);
    assert_eq!(info["home"], "notes");
    let results = run("phd", &["query", "--title", "Shared result"]);
    assert_eq!(results["total_results"], 3);
    let results = run("all-scenario", &["query", "--title", "Shared result"]);
    assert_eq!(results["total_results"], 1);

    let repeated_id = "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
    for name in ["notes", "phd"] {
        fs::write(
            root.join(name).join("owner.org"),
            format!(":PROPERTIES:\n:ID: {repeated_id}\n:END:\n#+title: Owner in {name}\n"),
        )
        .unwrap();
        fs::write(
            root.join(name).join("related.org"),
            format!("#+title: Related in {name}\n\n[[id:{repeated_id}]]\n"),
        )
        .unwrap();
    }
    fs::write(
        root.join("notes/handbook.md"),
        "# Personal handbook\n\n[Scenario guide](../all-scenario/scenario.md#example)\n",
    )
    .unwrap();
    fs::write(
        root.join("notes/ignored-handbook.md"),
        "# Personal handbook draft\n",
    )
    .unwrap();
    fs::write(
        root.join("all-scenario/scenario.md"),
        "# Scenario\n\n## Example\n\n[Personal handbook](../notes/handbook.md)\n",
    )
    .unwrap();

    let results = run("notes", &["query", "--title", "Personal handbook"]);
    assert_eq!(results["total_results"], 1);
    assert_eq!(results["results"][0]["ref"], "notes:handbook.md");
    let clean = run("notes", &["check", "--file-links", "--id-links"]);
    assert_eq!(clean["healthy"], true);
    for (name, source) in [("notes", "notes"), ("phd", "phd")] {
        let doc = run(
            "notes",
            &["get", &format!("{source}:related.org"), "--links"],
        );
        let target = &doc["links"][0]["target"];
        assert_eq!(target["source"], source);
        assert_eq!(target["title"], format!("Owner in {name}"));
        assert_eq!(target["uuid"], repeated_id);
    }
    let handbook = run("notes", &["get", "notes:handbook.md", "--links"]);
    assert_eq!(
        handbook["links"][0]["target"]["ref"],
        "all-scenario:scenario.md"
    );
    assert_eq!(handbook["links"][0]["target"]["line"], 3);
    assert_eq!(
        handbook["backlinks"][0]["source"]["ref"],
        "all-scenario:scenario.md"
    );

    let section = run(
        "notes",
        &["get", "all-scenario:scenario.md#example", "--headings"],
    );
    assert_eq!(section["line"], 3);
    assert_eq!(section["ref"], "all-scenario:scenario.md#example");
    assert_eq!(
        section["content"],
        "## Example\n\n[Personal handbook](../notes/handbook.md)\n"
    );

    use std::{io::Write as _, process::Stdio};
    let command = || {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, &root.join("config"));
        command.current_dir(root.join("notes")).env("HOME", root);
        command.args(["--output-format", "ndjson"]);
        command
    };
    let run_pipe = |record: &Value, args: &[&str]| {
        let mut child = command()
            .args(args)
            .arg("--from-stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{record}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let query = command()
        .args(["query", "--content", "Personal handbook]"])
        .output()
        .unwrap();
    assert!(
        query.status.success(),
        "{}",
        String::from_utf8_lossy(&query.stdout)
    );
    let passage: Value = serde_json::from_slice(&query.stdout).unwrap();
    assert_eq!(passage["ref"], "all-scenario:scenario.md");
    assert_eq!(passage["line"], 5);
    assert!(passage.get("uuid").is_none());
    let piped = run_pipe(&passage, &["get", "--no-content"]);
    assert_eq!(piped["ref"], passage["ref"]);
    assert_eq!(piped["line"], passage["line"]);
    let editor_log = root.join("editor.log");
    let editor = format!(
        "sh -c 'printf \"%s\\n\" \"$@\" > \"{}\"' editor",
        editor_log.display()
    );
    let opened = run_pipe(&section, &["open", "--editor", &editor]);
    assert_eq!(opened["ref"], section["ref"]);
    assert_eq!(opened["line"], 3);
    assert_eq!(
        fs::read_to_string(editor_log).unwrap(),
        format!("+3\n{}\n", root.join("all-scenario/scenario.md").display())
    );

    #[cfg(feature = "rag")]
    {
        let indexes = run("phd", &["rag", "status"]);
        let indexes = indexes["sources"].as_array().unwrap();
        assert_eq!(indexes.len(), 3);
        for (index, path) in indexes.iter().zip([
            "phd/.data/pkms-rag.sqlite3",
            "notes/.data/pkms-rag.sqlite3",
            "all-scenario/.data/pkms-rag.sqlite3",
        ]) {
            assert_eq!(index["db_path"], root.join(path).to_str().unwrap());
        }
    }

    fs::write(root.join("phd/.pkms.toml"), "[links]\npkms = \"~/notes\"\n").unwrap();
    let info = run("phd", &["info"]);
    assert_eq!(
        info["sources"][2]["via"],
        serde_json::json!(["phd", "pkms", "all-scenario"])
    );
}

#[test]
fn workspace_info_follows_directed_imports_through_cycles_and_diamonds() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["personal", "phd", "breeze", "other"] {
        fs::create_dir(dir.path().join(name)).unwrap();
    }
    for (name, links) in [
        (
            "personal",
            "[links]\nphd = '../phd'\nbreeze = '../breeze'\n",
        ),
        (
            "phd",
            "[links]\npersonal = '../personal'\nbreeze = '../breeze'\n",
        ),
        ("breeze", "[links]\nbreeze = '.'\n"),
        ("other", "[links]\nbreeze = '../breeze'\n"),
    ] {
        fs::write(dir.path().join(name).join(".pkms.toml"), links).unwrap();
    }

    let info = |name| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, dir.path());
        let output = command
            .arg("--project")
            .arg(dir.path().join(name))
            .args(["info", "--output-format", "json"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let sources = |name| {
        let info = info(name);
        assert_eq!(info["home"], name);
        info["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|source| source["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(sources("personal"), ["personal", "breeze", "phd"]);
    assert_eq!(sources("phd"), ["phd", "breeze", "personal"]);
    assert_eq!(sources("other"), ["other", "breeze"]);
    assert_eq!(sources("breeze"), ["breeze"]);
    assert!(info("missing")["sources"][0]["unavailable"].is_string());
    let mut command = Command::new(pkms_binary());
    configure_test_command(&mut command, dir.path());
    let unavailable = command
        .args([
            "--project",
            dir.path().join("missing").to_str().unwrap(),
            "query",
            "example",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(!unavailable.status.success());
    let error = serde_json::from_slice::<Value>(&unavailable.stdout).unwrap();
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("Source 'missing' unavailable")
    );
}

#[test]
fn workspace_lookup_keeps_org_ids_local_and_search_references_round_trip() {
    use std::{io::Write, process::Stdio};
    let dir = tempfile::tempdir().unwrap();
    let id = "4ac1657d-c10c-4c1a-86ff-3ee49be5326d";
    for source in ["home", "imported"] {
        fs::create_dir(dir.path().join(source)).unwrap();
        fs::write(
            dir.path().join(source).join("note.org"),
            format!(
                ":PROPERTIES:\n:ID: {id}\n:END:\n#+title: Shared title\n\nsource body {source}\n"
            ),
        )
        .unwrap();
    }
    fs::write(
        dir.path().join("home/.pkms.toml"),
        "[links]\nimported = '../imported'\n",
    )
    .unwrap();
    fs::write(dir.path().join("imported/.pkms.toml"), "").unwrap();
    let command = |workspace| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, dir.path());
        command.args([
            "--project",
            dir.path().join(workspace).to_str().unwrap(),
            "--output-format",
            "ndjson",
        ]);
        command
    };
    let bare = command("home").args(["get", id]).output().unwrap();
    assert!(
        bare.status.success(),
        "{}",
        String::from_utf8_lossy(&bare.stdout)
    );
    let row: Value = serde_json::from_slice(&bare.stdout).unwrap();
    assert_eq!(row["source"], "home");
    for (lookup, expected) in [
        (id.to_owned(), "home"),
        (format!("imported:{id}"), "imported"),
    ] {
        let output = command("home")
            .args(["resolve", "--uuid", &lookup])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let row: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(row["source"], expected);
    }

    let found = command("home")
        .args(["query", "source body"])
        .output()
        .unwrap();
    assert!(
        found.status.success(),
        "{}",
        String::from_utf8_lossy(&found.stdout)
    );
    let hits: Vec<Value> = String::from_utf8_lossy(&found.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(hits.len(), 2);
    let imported = hits.iter().find(|row| row["source"] == "imported").unwrap();
    assert_eq!(imported["uuid"], id);

    let mut get = command("home")
        .args(["get", "--from-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(get.stdin.take().unwrap(), "{imported}").unwrap();
    let resolved = get.wait_with_output().unwrap();
    assert!(
        resolved.status.success(),
        "{}",
        String::from_utf8_lossy(&resolved.stdout)
    );
    let row: Value = serde_json::from_slice(&resolved.stdout).unwrap();
    assert_eq!(row["source"], "imported");
    assert_eq!(row["line"], imported["line"]);
    assert!(
        row["content"]
            .as_str()
            .unwrap()
            .contains("source body imported")
    );

    let excluded = command("imported")
        .args(["get", &format!("home:{id}")])
        .output()
        .unwrap();
    assert!(!excluded.status.success());

    let editor_log = dir.path().join("editor-arguments");
    let mut open = command("home")
        .env("EDITOR_LOG", &editor_log)
        .args([
            "open",
            "--from-stdin",
            "--editor",
            r#"sh -c 'printf "%s\n" "$@" > "$EDITOR_LOG"' fixture-editor"#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(open.stdin.take().unwrap(), "{imported}").unwrap();
    let opened = open.wait_with_output().unwrap();
    assert!(
        opened.status.success(),
        "{}",
        String::from_utf8_lossy(&opened.stdout)
    );
    assert_eq!(
        fs::read_to_string(editor_log).unwrap(),
        format!("+6\n{}\n", dir.path().join("imported/note.org").display())
    );
}

#[cfg(feature = "web")]
#[test]
fn workspace_searches_transitive_project_docs_with_source_filters() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let project = dir.path().join("project");
    fs::create_dir(&notes).unwrap();
    fs::create_dir_all(project.join("docs")).unwrap();
    fs::write(
        notes.join("guide.org"),
        "#+title: Shared guide\n\n* Proof\n:PROPERTIES:\n:ID: proof-owner\n:CUSTOM_ID: proof-anchor\n:END:\n[[attachment:proof.pdf::2][Proof PDF]]\n[[attachment:../hidden.pdf][Outside attachment]]\n[[file:../project/docs/guide.md#detail][Project detail]]\n",
    )
    .unwrap();
    fs::create_dir_all(notes.join(".attach/pr/oof-owner")).unwrap();
    fs::write(
        notes.join(".attach/pr/oof-owner/proof.pdf"),
        "%PDF-1.0 linked attachment\n",
    )
    .unwrap();
    fs::write(
        notes.join(".attach/pr/hidden.pdf"),
        "%PDF hidden attachment\n",
    )
    .unwrap();
    let markdown = "# Shared guide\n\n[Research proof](../../notes/guide.org#proof-anchor)\n[Private draft](../excluded.md)\n[PDF](manual.pdf#page=2)\n\n## Detail\n\nSeparate project passage.\n";
    fs::write(project.join("docs/guide.md"), markdown).unwrap();
    fs::write(project.join("docs/manual.pdf"), "%PDF-1.0\n").unwrap();
    fs::write(project.join("docs/reference.md"), "# Reference\n").unwrap();
    fs::write(project.join("excluded.md"), "# Shared guide\n").unwrap();
    fs::write(
        project.join(".pkms-graph.json"),
        r#"{
        "version": 1,
        "edges": [
            {"source": "docs/guide.md", "target": "docs/reference.md", "kind": "citation",
             "evidence": {"path": "docs/guide.md", "line": 3, "text": "Citation evidence"}},
            {"source": "docs/guide.md", "target": "docs/reference.md", "kind": "bibliography",
             "evidence": {"path": "excluded.md", "line": 1, "text": "Excluded evidence"}}
        ]
    }"#,
    )
    .unwrap();
    let bridge = dir.path().join("bridge");
    fs::create_dir(&bridge).unwrap();
    fs::write(
        notes.join(".pkms.toml"),
        "[links]\nbridge = '../bridge'\nnotes-alias = '.'\n",
    )
    .unwrap();
    fs::write(
        bridge.join(".pkms.toml"),
        "[links]\nproject = '../project'\n",
    )
    .unwrap();
    fs::write(
        project.join(".pkms.toml"),
        "ignore_patterns = ['excluded.md']\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, dir.path());
        let output = command
            .args([
                "--project",
                notes.to_str().unwrap(),
                "--output-format",
                "json",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let hits = run(&["query", "Shared guide", "--source", "project"]);
    assert_eq!(hits["total_results"], 1);
    assert_eq!(hits["results"][0]["ref"], "project:docs/guide.md");
    let resolved = run(&["resolve", "--title", "Shared guide", "--exact"]);
    assert_eq!(resolved["total"], 2);
    assert!(
        resolved["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["ref"] == "notes:guide.org")
    );
    assert!(
        resolved["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["ref"] == "project:docs/guide.md")
    );
    let doc = run(&["get", "project:docs/guide.md"]);
    assert_eq!(doc["content"], markdown);
    let linked = run(&["get", "project:docs/guide.md", "--links", "--no-content"]);
    let links = linked["links"].as_array().unwrap();
    let cross = links
        .iter()
        .find(|edge| edge["target"]["source"] == "notes")
        .unwrap();
    assert_eq!(cross["target"]["ref"], "notes:guide.org");
    assert_eq!(cross["target"]["line"], 3);
    let citation = links
        .iter()
        .find(|edge| edge["kind"] == "citation")
        .unwrap();
    assert_eq!(citation["evidence"]["line"], 3);
    assert_eq!(citation["evidence_text"], "Citation evidence");
    let hidden_evidence = links
        .iter()
        .find(|edge| edge["kind"] == "bibliography")
        .unwrap();
    assert!(hidden_evidence.get("evidence_text").is_none());
    let pdf = links
        .iter()
        .find(|edge| edge["declared_target"] == "manual.pdf#page=2")
        .unwrap();
    assert_eq!(pdf["kind"], "asset");
    assert_eq!(pdf["asset"]["fragment"], "page=2");
    let excluded = links
        .iter()
        .find(|edge| edge["declared_target"] == "../excluded.md")
        .unwrap();
    assert!(excluded["target"].is_null());
    assert_eq!(excluded["kind"], "asset");
    assert!(excluded.get("issue").is_none());
    let note = run(&["get", "notes:guide.org", "--links", "--no-content"]);
    assert!(note["links"].as_array().unwrap().iter().any(|edge| {
        edge["target"]["ref"] == "project:docs/guide.md" && edge["target"]["line"] == 7
    }));
    assert_eq!(
        note["backlinks"][0]["source"]["ref"],
        "project:docs/guide.md"
    );
    assert!(doc.get("uuid").is_none());

    use super::serve::http_get;
    use std::{
        io::{BufRead, BufReader},
        process::Stdio,
    };
    let _server_lock = super::lock_server_test();
    let mut command = Command::new(pkms_binary());
    configure_test_command(&mut command, dir.path());
    let mut child = command
        .args([
            "--project",
            notes.to_str().unwrap(),
            "serve",
            "project:docs/guide.md",
            "--port",
            "0",
            "--output-format",
            "ndjson",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut startup = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut startup)
        .unwrap();
    let event: Value = serde_json::from_str(&startup).unwrap();
    let (host, route) = event["url"]
        .as_str()
        .unwrap_or_else(|| panic!("Server did not start: {event}"))
        .trim_start_matches("http://")
        .split_once('/')
        .unwrap();
    let project_page = http_get(host, &format!("/{route}"));
    let org_page = http_get(host, "/?file=notes%3Aguide.org");
    let preview = http_get(
        host,
        "/workspace/context?file=project%3Adocs%2Fguide.md&line=7",
    );
    let attachment = http_get(
        host,
        "/project-asset?file=notes%3Aguide.org&target=attachment%3Aproof.pdf%3A%3A2",
    );
    let denied_attachment = http_get(
        host,
        "/project-asset?file=notes%3Aguide.org&target=attachment%3A..%2Fhidden.pdf",
    );
    let pdf = http_get(
        host,
        "/project-asset?file=project%3Adocs%2Fguide.md&target=manual.pdf%23page%3D2",
    );
    let hidden = http_get(host, "/?file=project%3Aexcluded.md");
    let graph = http_get(host, "/workspace/graph-data");
    let search = http_get(
        host,
        "/workspace/search?q=Shared+guide&scope=Note&source=notes",
    );
    let sources = http_get(host, "/workspace/sources");
    let refresh_start = std::time::Instant::now();
    fs::write(
        notes.join("new.md"),
        "# Refreshed guide\n\n## New anchor\n\nMixed refresh.\n",
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let refreshed = loop {
        let response = http_get(host, "/?file=notes%3Anew.md");
        if response.contains("Refreshed guide") || std::time::Instant::now() >= deadline {
            break response;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    eprintln!(
        "Mixed viewer refresh fixture: {:?}",
        refresh_start.elapsed()
    );
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(project_page.contains("HTTP/1.1 200 OK"));
    assert!(project_page.contains("/?file=notes%3Aguide.org#h-3"));
    assert!(project_page.contains("Citation evidence"));
    assert!(project_page.contains("#page=2"));
    assert!(!project_page.contains("Excluded evidence"));
    assert!(org_page.contains("project%3Adocs%2Fguide.md"));
    assert!(preview.contains("Separate project passage."));
    assert!(org_page.contains("attachment%3Aproof.pdf%3A%3A2#page=2"));
    assert!(attachment.contains("linked attachment"));
    assert!(denied_attachment.contains("404"));
    assert!(pdf.contains("Content-Type: application/pdf"));
    assert!(hidden.contains("404"));
    assert!(graph.contains("project:docs/guide.md"));
    assert!(graph.contains("notes:guide.org"));
    assert!(!graph.contains("notes-alias:guide.org"));
    let found: Value = serde_json::from_str(search.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["source"], "notes");
    assert!(sources.contains("[\"notes\",\"project\"]"));
    assert!(refreshed.contains("Refreshed guide"));
    assert!(refreshed.contains("id=\"new-anchor\""));
}

#[test]
fn workspace_links_use_the_declaring_source_and_report_cross_source_backlinks() {
    let dir = tempfile::tempdir().unwrap();
    let id = "e8c61f18-460d-4c36-ab11-79aaf752507d";
    for source in ["home", "imported"] {
        fs::create_dir(dir.path().join(source)).unwrap();
        fs::write(
            dir.path().join(source).join("target.org"),
            format!(
                "#+title: {source} target\n\n* Section\n:PROPERTIES:\n:ID: {id}\n:END:\nContent\n"
            ),
        )
        .unwrap();
    }
    fs::write(
        dir.path().join("imported/start.org"),
        format!("#+title: Start\n\n[[id:{id}][Local section]]\n[[file:../home/target.org::*Section][Cross-source section]]\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join("home/.pkms.toml"),
        "[links]\nimported = '../imported'\n",
    )
    .unwrap();
    fs::write(dir.path().join("imported/.pkms.toml"), "").unwrap();

    let run = |workspace, target| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, dir.path());
        let output = command
            .args([
                "--project",
                dir.path().join(workspace).to_str().unwrap(),
                "get",
                target,
                "--links",
                "--no-content",
                "--output-format",
                "json",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let start = run("home", "imported:start.org");
    let links = start["links"].as_array().unwrap();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0]["source"]["line"], 3);
    assert_eq!(links[1]["source"]["line"], 4);
    assert_eq!(links[0]["target"]["source"], "imported");
    assert_eq!(links[0]["target"]["uuid"], id);
    assert_eq!(links[0]["target"]["line"], 3);
    assert_eq!(links[1]["target"]["source"], "home");
    assert_eq!(links[1]["target"]["line"], 3);
    assert_eq!(
        run("home", "home:target.org")["backlinks"][0]["source"]["source"],
        "imported"
    );

    let independent = run("imported", "start.org");
    assert_eq!(independent["links"][0]["target"]["source"], "imported");
    assert!(independent["links"][1]["target"].is_null());

    let mut command = Command::new(pkms_binary());
    configure_test_command(&mut command, dir.path());
    let route = command
        .args([
            "--project",
            dir.path().join("home").to_str().unwrap(),
            "path",
            "home:target.org",
            "imported:start.org",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(
        route.status.success(),
        "{}",
        String::from_utf8_lossy(&route.stdout)
    );
    let route: Value = serde_json::from_slice(&route.stdout).unwrap();
    assert_eq!(route["hops"], 1);
    assert_eq!(route["path"][0]["source"], "home");
    assert_eq!(route["path"][1]["source"], "imported");

    fs::write(dir.path().join("home/isolated.org"), "#+title: Isolated\n").unwrap();
    let inspect = |workspace, args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, dir.path());
        let output = command
            .args([
                "--project",
                dir.path().join(workspace).to_str().unwrap(),
                "--output-format",
                "json",
            ])
            .args(args)
            .output()
            .unwrap();
        (
            output.status,
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        )
    };
    let (_, healthy) = inspect("home", &["validate", "imported:start.org"]);
    assert_eq!(healthy["healthy"], true);
    let (_, limited) = inspect("imported", &["validate", "start.org"]);
    assert_eq!(limited["healthy"], true);
    assert!(independent["links"][1].get("issue").is_none());
    assert_eq!(independent["links"][1]["kind"], "asset");
    let (status, report) = inspect("imported", &["check", "--file-links"]);
    assert!(status.success());
    assert_eq!(report["healthy"], true);
    let (status, report) = inspect("home", &["check", "--id-links"]);
    assert!(status.success());
    assert_eq!(report["healthy"], true);
    let (_, stats) = inspect("home", &["stats"]);
    assert_eq!(stats["total_notes"], 4);
    assert_eq!(stats["cross_source_links"], 1);
    let (_, hubs) = inspect("home", &["stats", "--hubs", "1"]);
    assert_eq!(hubs["hubs"][0]["ref"], "imported:start.org");
    let (_, orphans) = inspect("home", &["orphans"]);
    assert_eq!(orphans["orphans"][0]["ref"], "home:isolated.org");
    let (_, related) = inspect("home", &["suggest", "imported:start.org"]);
    assert_eq!(related["suggestions"].as_array().unwrap().len(), 2);

    fs::write(
        dir.path().join("home/isolated.org"),
        "#+title: Isolated\n#+filetags: :audit:\n\nThe imported target has an overview.\n",
    )
    .unwrap();
    let (_, tags) = inspect("home", &["tags"]);
    assert_eq!(tags["tags"][0]["tag"], "audit");
    let (_, mentions) = inspect("home", &["mentions", "home:isolated.org"]);
    assert_eq!(mentions["mentions"][0]["ref"], "imported:target.org");
    let (_, incoming) = inspect("home", &["mentions", "--incoming", "imported:target.org"]);
    assert_eq!(
        incoming["mentions"][0]["source_location"]["ref"],
        "home:isolated.org"
    );
    let (_, heading) = inspect(
        "home",
        &[
            "get",
            "imported:target.org",
            "--heading",
            "Section",
            "--headings",
        ],
    );
    assert_eq!(heading["line"], 3);
    assert_eq!(heading["headings"][0]["title"], "Section");
    assert!(
        heading["content"]
            .as_str()
            .unwrap()
            .starts_with("* Section")
    );

    fs::write(
        dir.path().join("imported/duplicate.org"),
        format!(":PROPERTIES:\n:ID: {id}\n:END:\n#+title: Duplicate in the importing source\n"),
    )
    .unwrap();
    let (status, duplicate) = inspect("home", &["check", "--id-links"]);
    assert_eq!(status.code(), Some(1));
    let locations = duplicate["issues"].as_array().unwrap();
    assert_eq!(
        locations
            .iter()
            .filter(|row| row["kind"] == "duplicate_id")
            .count(),
        2
    );
    assert!(locations.iter().all(|row| row["source"] == "imported"));
    let (status, error) = inspect("home", &["get", &format!("imported:{id}")]);
    assert_eq!(status.code(), Some(1));
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("Ambiguous Org ID")
    );
}

#[cfg(feature = "rag")]
#[test]
fn workspace_index_refreshes_each_root_and_reports_source_failures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["notes", "project", "research"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(
            root.join(name).join("guide.md"),
            "# Guide\n\nIndex this document.\n",
        )
        .unwrap();
    }
    fs::write(
        root.join("notes/.pkms.toml"),
        "[links]\nmissing = '../missing'\nproject = '../project'\n",
    )
    .unwrap();
    fs::write(
        root.join("project/.pkms.toml"),
        "[rag]\nindex_dir = 'index'\n[links]\nnotes = '../notes'\nresearch = '../research'\n",
    )
    .unwrap();
    let index = |args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, root);
        command
            .env("PKMS_RAG_EMBEDDING_PROVIDER", "hash")
            .current_dir(root.join("notes"))
            .args(["rag", "index"])
            .args(args)
            .output()
            .unwrap()
    };

    let out = index(&[]);
    assert!(out.status.success(), "{out:?}");
    assert!(root.join("notes/.data/pkms-rag.sqlite3").is_file());
    assert!(!root.join("project/index/pkms-rag.sqlite3").exists());

    let out = index(&["--workspace", "--force-rebuild"]);
    assert!(!out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Index failed for source 'missing'"),
        "{stderr}"
    );
    assert!(stdout.contains("3 indexed, 1 failed"), "{stdout}");
    assert!(root.join("project/index/pkms-rag.sqlite3").is_file());
    assert!(root.join("research/.data/pkms-rag.sqlite3").is_file());
    assert!(!root.join("missing").exists());

    let out = index(&["--workspace", "--rag-db", "custom.sqlite3"]);
    assert!(!out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--workspace") && stderr.contains("--rag-db"),
        "{stderr}"
    );
    assert!(!root.join("notes/custom.sqlite3").exists());

    fs::create_dir(root.join("missing")).unwrap();
    fs::write(root.join("missing/guide.md"), "# Guide\n\nAvailable now.\n").unwrap();
    let out = index(&["--workspace"]);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("4 indexed, 0 failed"), "{stdout}");
    assert!(root.join("missing/.data/pkms-rag.sqlite3").is_file());
}

#[cfg(feature = "rag")]
#[test]
fn workspace_retrieval_uses_fresh_visible_passages_from_independent_indexes() {
    use std::{io::Write, process::Stdio};
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let project = dir.path().join("project");
    fs::create_dir(&notes).unwrap();
    fs::create_dir_all(project.join("docs")).unwrap();
    fs::write(notes.join("route.org"), ":PROPERTIES:\n:ID: route\n:END:\n#+title: Org routing\n\n* Route\nAster routing in the notebook.\n").unwrap();
    fs::write(
        project.join("docs/route.md"),
        "# Project routing\n\n## Delivery\n\nAster routing in the project.\n",
    )
    .unwrap();
    fs::write(
        project.join("excluded.md"),
        "# Hidden routing\n\nAster routing excluded.\n",
    )
    .unwrap();
    fs::write(project.join("docs/paper.pdf"), "%PDF-1.0\n").unwrap();
    fs::write(
        project.join("docs/paper.org"),
        "#+title: Research paper\n\n[[pdf:paper.pdf::5]]\n\nJade evidence in the paper.\n",
    )
    .unwrap();
    fs::write(
        project.join(".pkms.toml"),
        "ignore_patterns = ['excluded.md']\n[rag]\nmode = \"bm25\"\nembedding_provider = \"hash\"\n",
    )
    .unwrap();
    fs::write(
        notes.join(".pkms.toml"),
        "[links]\nproject = '../project'\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("missing")).unwrap();
    fs::write(dir.path().join("missing/.pkms.toml"), "").unwrap();
    fs::write(
        dir.path().join("missing/guide.org"),
        "#+title: Offline guide\n\nJade evidence without an index.\n",
    )
    .unwrap();
    let command = || {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, dir.path());
        command.env("PKMS_RAG_EMBEDDING_PROVIDER", "hash");
        command
    };
    let run = |args: &[&str]| {
        let out = command().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    run(&[
        "--project",
        notes.to_str().unwrap(),
        "rag",
        "index",
        "--rag-db",
        notes.join(".data/pkms-rag.sqlite3").to_str().unwrap(),
    ]);
    run(&["--project", project.to_str().unwrap(), "rag", "index"]);
    let query = |budget| {
        serde_json::from_str::<Value>(&run(&[
            "--project",
            notes.to_str().unwrap(),
            "rag",
            "retrieve",
            "Aster routing",
            "--mode",
            "bm25",
            "--limit",
            "3",
            "--max-token-budget",
            budget,
            "--output-format",
            "json",
        ]))
        .unwrap()
    };
    let found = query("200");
    let rows = found["results"].as_array().unwrap();
    assert!(rows.iter().any(|row| row["source"] == "notes"));
    assert!(rows.iter().any(|row| row["source"] == "project"));
    assert!(
        !rows
            .iter()
            .any(|row| row["text"].as_str().unwrap().contains("excluded"))
    );
    assert!(
        found["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|source| source["last_indexed_at"].is_number())
    );
    assert!(query("1")["results"].as_array().unwrap().is_empty());
    let paper: Value = serde_json::from_str(&run(&[
        "--project",
        notes.to_str().unwrap(),
        "rag",
        "retrieve",
        "Jade evidence",
        "--mode",
        "bm25",
        "--output-format",
        "json",
    ]))
    .unwrap();
    assert_eq!(paper["results"][0]["pdf"]["page"], 5);
    assert_eq!(paper["results"][0]["ref"], "project:docs/paper.org");
    let selected = rows.iter().find(|row| row["source"] == "project").unwrap();
    assert_eq!(selected["ref"], "project:docs/route.md#delivery");
    assert!(selected.get("uuid").is_none());
    let mut get = command()
        .args([
            "--project",
            notes.to_str().unwrap(),
            "get",
            "--from-stdin",
            "--output-format",
            "json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(get.stdin.take().unwrap(), "{selected}").unwrap();
    let output = get.wait_with_output().unwrap();
    assert!(output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ref"], "project:docs/route.md#delivery");
    assert_eq!(result["line"], selected["start_line"]);
    assert!(
        result["content"]
            .as_str()
            .unwrap()
            .starts_with("## Delivery")
    );
    let mut open = command()
        .args([
            "--project",
            notes.to_str().unwrap(),
            "open",
            "--from-stdin",
            "--editor",
            "true",
            "--output-format",
            "json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(open.stdin.take().unwrap(), "{selected}").unwrap();
    let output = open.wait_with_output().unwrap();
    assert!(output.status.success());
    let opened: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(opened["ref"], selected["ref"]);
    assert_eq!(opened["line"], selected["start_line"]);
    fs::write(
        project.join("docs/route.md"),
        "# Project routing\n\nRewritten passage.\n",
    )
    .unwrap();
    let changed = query("200");
    assert!(
        !changed["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["source"] == "project")
    );
    assert_eq!(changed["sources"][1]["changed_notes"], 1);

    let missing: Value = serde_json::from_str(&run(&[
        "--project",
        dir.path().join("missing").to_str().unwrap(),
        "rag",
        "status",
        "--output-format",
        "json",
    ]))
    .unwrap();
    assert_eq!(missing["sources"][0]["index_exists"], false);
    let fallback: Value = serde_json::from_str(&run(&[
        "--project",
        dir.path().join("missing").to_str().unwrap(),
        "rag",
        "retrieve",
        "Jade evidence",
        "--mode",
        "bm25",
        "--output-format",
        "json",
    ]))
    .unwrap();
    assert_eq!(fallback["results"][0]["reason"], "lexical-fallback");
    assert_eq!(fallback["results"][0]["ref"], "missing:guide.org");
    assert!(!dir.path().join("missing/.data").exists());
}

#[test]
fn shared_graph_preserves_mixed_paths_hubs_orphans_and_mentions() {
    let dir = super::check::mixed_check_fixture();
    let root = dir.path().join("mixed");
    write_file(
        &root,
        "anchor.org",
        "#+title: Launch specs\n\n[[file:guide.md][Guide]]\n\nQuiet notebook.\n",
    );
    write_file(&root, "quiet.md", "# Quiet notebook\n\nNo file links.\n");
    let invoke = |args: &[&str]| super::check::run_mixed_check(&root, args);
    let (path, status) = invoke(&["path", "anchor.org", "note.org"]);
    assert!(status.success(), "{path}");
    assert_eq!(path["hops"], 2);
    assert!(
        path["path"][1]["ref"]
            .as_str()
            .unwrap()
            .ends_with(":guide.md")
    );

    let (hubs, status) = invoke(&["stats", "--hubs", "3"]);
    assert!(status.success(), "{hubs}");
    assert_eq!(hubs["hubs"][0]["title"], "Guide");
    let (orphans, status) = invoke(&["orphans"]);
    assert!(status.success(), "{orphans}");
    assert_eq!(orphans["count"], 1);
    assert_eq!(orphans["orphans"][0]["title"], "Quiet notebook");
    assert!(orphans["orphans"][0].get("uuid").is_none());

    let (suggestions, status) = invoke(&["suggest", "anchor.org"]);
    assert!(status.success(), "{suggestions}");
    assert_eq!(suggestions["suggestions"][0]["title"], "Guide");
    let (mentions, status) = invoke(&["mentions", "anchor.org"]);
    assert!(status.success(), "{mentions}");
    assert!(
        mentions["mentions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["title"] == "Quiet notebook" && entry.get("uuid").is_none() })
    );
}

#[test]
fn linked_project_names_are_unique_even_when_a_root_has_already_been_visited() {
    let dir = tempfile::tempdir().unwrap();
    let roots = dir.path();
    for name in ["main", "first", "second", "branch"] {
        fs::create_dir(roots.join(name)).unwrap();
    }
    fs::write(
        roots.join("main/.pkms.toml"),
        "[links]
a = '../first'
b = '../branch'
visible = '../second'
",
    )
    .unwrap();
    fs::write(
        roots.join("branch/.pkms.toml"),
        "[links]
a = '../second'
",
    )
    .unwrap();
    let mut command = Command::new(pkms_binary());
    configure_test_command(&mut command, roots);
    let output = command
        .arg("--project")
        .arg(roots.join("main"))
        .args(["info", "--output-format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("multiple directories named 'a'")
    );
}
