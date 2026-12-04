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
        format!("db_root = \"{}\"\n", db_root.display()),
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
        .env_remove("PKMS_DB_ROOT")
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
        .env("PKMS_DB_ROOT", &env_root)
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
            "--db",
            cli_root.to_str().unwrap(),
            "--output-format",
            "json",
            "stats",
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("PKMS_DB_ROOT", &env_root)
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
            "--db",
            root.to_str().unwrap(),
            "--output-format",
            "ndjson",
            "init-config",
            "--db",
            root.to_str().unwrap(),
        ])
        .env("XDG_CONFIG_HOME", config_home.path())
        .env_remove("PKMS_DB_ROOT")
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
            command.env("PKMS_DB_ROOT", root);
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
        &["--db", personal.to_str().unwrap(), "task", "list"],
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
