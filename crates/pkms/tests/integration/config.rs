use super::*;
use std::process::Command;

fn parse_json_stdout(output: &std::process::Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "command failed\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_str(stdout.trim()).unwrap_or_else(|e| panic!("invalid JSON: {stdout}\n{e}"))
}

fn write_config(config_home: &std::path::Path, db_root: &std::path::Path) {
    std::fs::write(
        config_home.join("pkms.toml"),
        format!("default_project = \"{}\"\n", db_root.display()),
    )
    .unwrap();
}

#[test]
fn test_db_root_from_config_file() {
    let (_db_dir, root) = setup_db();
    let config_home = tempfile::tempdir().unwrap();
    write_config(config_home.path(), &root);

    let output = Command::new(pkms_binary())
        .args(["--output-format", "json", "stats"])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
        .output()
        .unwrap();
    let v = parse_json_stdout(&output);

    assert!(v["total_notes"].as_u64().unwrap_or(0) > 0);
}

#[test]
fn test_env_db_root_overrides_config_file() {
    let (_configured_dir, configured_root) = setup_empty_db();
    let (_env_dir, env_root) = setup_db();
    let config_home = tempfile::tempdir().unwrap();
    write_config(config_home.path(), &configured_root);

    let output = Command::new(pkms_binary())
        .args(["--output-format", "json", "stats"])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PKMS_PROJECT_ROOT", &env_root)
        .output()
        .unwrap();
    let v = parse_json_stdout(&output);

    assert!(v["total_notes"].as_u64().unwrap_or(0) > 0);
}

#[test]
fn test_cli_db_root_overrides_env_and_config_file() {
    let (_configured_dir, configured_root) = setup_empty_db();
    let (_env_dir, env_root) = setup_empty_db();
    let (_cli_dir, cli_root) = setup_db();
    let config_home = tempfile::tempdir().unwrap();
    write_config(config_home.path(), &configured_root);

    let output = Command::new(pkms_binary())
        .args([
            "--project",
            cli_root.to_str().unwrap(),
            "--output-format",
            "json",
            "stats",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PKMS_PROJECT_ROOT", &env_root)
        .output()
        .unwrap();
    let v = parse_json_stdout(&output);

    assert!(v["total_notes"].as_u64().unwrap_or(0) > 0);
}

#[test]
fn test_init_config_ndjson_emits_single_json_line() {
    let (_db_dir, root) = setup_empty_db();
    let config_home = tempfile::tempdir().unwrap();
    let output = Command::new(pkms_binary())
        .args([
            "--output-format",
            "ndjson",
            "init-config",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_PROJECT_ROOT")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "command failed\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value = assert_single_ndjson_object(&["init-config"], &stdout);
    assert_eq!(
        value["created"].as_str().unwrap(),
        config_home.path().join("pkms.toml").to_string_lossy()
    );
}

#[test]
fn local_config_selects_the_root_for_tasks_and_note_creation() {
    let dir = tempfile::tempdir().unwrap();
    let personal = dir.path().join("personal");
    let project = dir.path().join("project");
    let subdir = project.join("docs");
    let config_home = dir.path().join("config");
    for path in [&personal, &subdir, &config_home] {
        fs::create_dir_all(path).unwrap();
    }
    write_config(&config_home, &personal);
    fs::write(project.join(".pkms.toml"), "").unwrap();
    for (root, title) in [(&personal, "Personal task"), (&project, "Project task")] {
        fs::write(root.join("tasks.org"), format!("* TODO {title}\n")).unwrap();
    }

    let invoke = |cwd: &Path, args: &[&str], env_root: Option<&Path>| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, &config_home);
        if let Some(root) = env_root {
            command.env("PKMS_PROJECT_ROOT", root);
        }
        let output = command
            .current_dir(cwd)
            .args(["--output-format", "json"])
            .args(args)
            .output()
            .unwrap();
        parse_json_stdout(&output)
    };

    let list_args = ["task", "list"];
    let result = invoke(&subdir, &list_args, None);
    assert_eq!(result["total"], 1);
    assert_eq!(result["items"][0]["title"], "Project task");

    let result = invoke(&subdir, &list_args, Some(&personal));
    assert_eq!(result["items"][0]["title"], "Personal task");
    let result = invoke(
        &subdir,
        &["--project", personal.to_str().unwrap(), "task", "list"],
        Some(&project),
    );
    assert_eq!(result["items"][0]["title"], "Personal task");
    let result = invoke(dir.path(), &list_args, None);
    assert_eq!(result["items"][0]["title"], "Personal task");

    let result = invoke(&subdir, &["new", "Local note", "--create"], None);
    let path = Path::new(result["path"].as_str().unwrap());
    assert!(path.starts_with(&project));
    assert!(path.is_file());
    assert!(!personal.join("roam").exists());
}

#[test]
fn marked_default_and_explicit_projects_share_reads_and_local_agenda() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let marked = dir.path().join("marked");
    let other = dir.path().join("other");
    for path in [&config, &marked, &other] {
        fs::create_dir(path).unwrap();
    }
    write_file(&config, "pkms.toml", "default_project = '../marked'\n");
    write_file(
        &marked,
        ".pkms.toml",
        "[agenda]\nopen_todo_states = ['NEXT']\n",
    );
    write_file(&marked, "manual.md", "# Marked manual\n");
    write_file(&marked, "tasks.org", "* NEXT Selected task\n");
    let invoke = |args: &[&str]| {
        let mut command = Command::new(pkms_binary());
        configure_test_command(&mut command, &config);
        parse_json_stdout(
            &command
                .current_dir(&other)
                .args(["--output-format", "json"])
                .args(args)
                .output()
                .unwrap(),
        )
    };
    for args in [
        vec!["query", "Marked manual"],
        vec!["--project", "../marked", "query", "Marked manual"],
    ] {
        let output = invoke(&args);
        let rows = output["results"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0]["ref"].as_str().unwrap().ends_with(":manual.md"));
    }
    let output = invoke(&["--project", "../marked", "task", "list"]);
    assert_eq!(output["items"][0]["title"], "Selected task");
}

#[test]
fn explicit_unmarked_project_supports_heading_discovery_and_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_file(
        root,
        "manual.md",
        "# Marked text\n\n## Workflow\n\nFirst.\n\n## Workflow\n\nSecond.\n",
    );
    let path = root.to_str().unwrap();
    for args in [
        vec!["query", "--title", "Workflow"],
        vec!["resolve", "--title", "Workflow", "--exact"],
    ] {
        let (output, status) =
            run_json(&[&["--project", path, "--output-format", "json"][..], &args].concat());
        assert!(status.success(), "{output}");
        let rows = output["results"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let reference = rows[1]["ref"].as_str().unwrap();
        assert!(reference.ends_with(":manual.md#workflow-1"), "{reference}");
        assert!(rows[1].get("uuid").is_none());
        let (section, status) = run_json(&[
            "--project",
            path,
            "--output-format",
            "json",
            "get",
            reference,
        ]);
        assert!(status.success(), "{section}");
        assert_eq!(section["content"], "## Workflow\n\nSecond.\n");
        #[cfg(unix)]
        {
            let (opened, status) = run_json(&[
                "--project",
                path,
                "--output-format",
                "json",
                "open",
                reference,
                "--editor",
                "true",
            ]);
            assert!(status.success(), "{opened}");
            assert_eq!(opened["line"], 7);
        }
    }
}
