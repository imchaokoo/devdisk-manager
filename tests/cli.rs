use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn invoke(home: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_devdisk-manager"));
    cmd.env("HOME", home)
        .env("USERPROFILE", home)
        .current_dir(home)
        .args(args)
        .output()
        .unwrap()
}
fn ok(home: &Path, args: &[&str]) -> Value {
    let out = invoke(home, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn a_full_simulation_without_any_real_drive() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("books")).unwrap();
    fs::write(root.join("books/笔记.md"), b"safe").unwrap();
    let id = ok(root, &["simulate"])["marker"]["diskId"].clone();
    assert!(id.is_string());
    assert_eq!(
        ok(root, &["validate", "simulator/DevMac"])["marker"]["diskId"],
        id
    );
    assert_eq!(
        ok(root, &["watch", "--once", "--root", "simulator"])[0]["marker"]["diskId"],
        id
    );
    assert_eq!(
        ok(root, &["scan-storage", "--home", ".", "--json"])["candidate_bytes"],
        4
    );
    let destination = "simulator/Shared/Documents/test";
    for cmd in ["plan", "copy"] {
        let report = ok(root, &[cmd, "books", destination]);
        assert_eq!(report["files"], 1);
        assert!(!root.join(destination).exists());
    }
    let receipt = ok(root, &["copy", "books", destination, "--confirm"]);
    assert_eq!(receipt, ok(root, &["verify", destination]));
    assert_eq!(
        receipt,
        ok(root, &["restore", destination, "restored", "--confirm"])
    );
    assert_eq!(fs::read(root.join("restored/笔记.md")).unwrap(), b"safe");
    assert!(root.join("books/笔记.md").is_file());
    assert_eq!(ok(root, &["eject", "simulator"])["eject_requested"], false);
    assert!(!invoke(
        root,
        &["eject", "simulator", "--confirm", id.as_str().unwrap()]
    )
    .status
    .success());
}

#[test]
fn template_roundtrip_offline() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    ok(home, &["simulate"]);
    let file = home.join(".editorconfig");
    fs::write(&file, "root = true").unwrap();
    let backup = ok(
        home,
        &["config", "backup", "simulator", "editorconfig", "--confirm"],
    );
    fs::write(&file, "root = false").unwrap();
    let applied = ok(
        home,
        &[
            "config",
            "apply",
            "simulator",
            "editorconfig",
            backup["revision"].as_str().unwrap(),
            "--confirm",
        ],
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "root = true");
    fs::rename(home.join("simulator"), home.join("offline")).unwrap();
    ok(
        home,
        &[
            "config",
            "rollback",
            "editorconfig",
            applied["rollback_revision"].as_str().unwrap(),
            "--confirm",
        ],
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "root = false");
}

#[test]
fn run_defaults_to_preview_and_child_sees_the_current_profile() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    ok(home, &["simulate"]);
    let env = ok(home, &["run", "simulator", "--", "missing-executable"]);
    assert_eq!(env, ok(home, &["env", "simulator"]));
    let out = if cfg!(windows) {
        invoke(
            home,
            &[
                "run",
                "simulator",
                "--confirm",
                "--",
                "cmd.exe",
                "/D",
                "/C",
                "echo %DEVDISK_PROFILE%",
            ],
        )
    } else {
        invoke(
            home,
            &[
                "run",
                "simulator",
                "--confirm",
                "--",
                "/bin/sh",
                "-c",
                r#"printf '%s' "$DEVDISK_PROFILE""#,
            ],
        )
    };
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        env["profile"].as_str().unwrap()
    );
}

#[test]
fn refuse_unsafe_arguments_without_writing() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    assert!(!invoke(home, &["simulate", "--root"]).status.success());
    assert!(!home.join("simulator").exists());
    ok(home, &["simulate"]);
    assert!(!invoke(
        home,
        &["clone", "simulator", "file:///host", "repo", "--confirm"]
    )
    .status
    .success());
    assert!(!invoke(home, &["env", "simulator", "--profile", "../x"])
        .status
        .success());
    assert!(!invoke(home, &["init", "simulator"]).status.success());
}

#[test]
fn home_plan_is_read_only_and_projects_each_platform() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for file in [
        "workspace/笔记.md",
        ".nvm/tool",
        ".gradle/caches/archive",
        ".cargo/credentials.toml",
    ] {
        let path = home.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "test").unwrap();
    }
    for (profile, base) in [
        ("mac-arm64", "DevMac"),
        ("mac-x64", "DevMac"),
        ("windows-x64", "DevWin"),
    ] {
        let args = [
            "plan",
            "disk",
            "--home",
            ".",
            "--profile",
            profile,
            "--json",
        ];
        let plan = ok(home, &args);
        assert_eq!(plan["profile"], profile);
        let summary = &plan["summary"];
        for key in [
            "copyBytes",
            "reviewBytes",
            "keptLocalBytes",
            "rebuildableBytes",
        ] {
            assert_eq!(summary[key], 4);
        }
        assert_eq!(summary["blockedEntries"], 0);
        let items = plan["entries"].as_array().unwrap();
        let candidate = items.iter().find(|i| i["name"] == "Workspace").unwrap();
        let dest = Path::new(candidate["destination"].as_str().unwrap());
        let suffix = Path::new(base).join(profile).join("Imports/workspace");
        assert!(dest.ends_with(suffix));
        for i in items {
            if i["advice"] == "keep local" {
                assert_eq!(i["source"], i["destination"]);
            }
        }
        assert!(!home.join("disk").exists());
    }
    let report = ok(home, &["plan", "workspace/disk", "--home", ".", "--json"]);
    assert_eq!(report["summary"]["blockedEntries"], 1);
    assert_eq!(report["summary"]["copyBytes"], 0);
    assert_eq!(report["blockedReasons"].as_array().unwrap().len(), 1);
    assert!(!home.join("workspace/disk").exists());
    assert!(!invoke(home, &["plan", "--profile", "../x", "--home", "."])
        .status
        .success());
}

#[test]
fn apps_are_independent_of_other_storage() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join("Applications/Test.app")).unwrap();
    fs::write(home.join("Applications/Test.app/readme"), "abc").unwrap();
    fs::create_dir(home.join("books")).unwrap();
    let report = ok(home, &["scan-apps", "--home", ".", "--json"]);
    assert_eq!(report["total_bytes"], 3);
    assert_eq!(report["entries"].as_array().unwrap().len(), 1);
    assert_eq!(report["entries"][0]["name"], "Test");
}

#[cfg(unix)]
#[test]
fn partial_sources_and_aliased_destinations_are_blocked() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join("workspace/nested")).unwrap();
    fs::create_dir(home.join("books")).unwrap();
    symlink(home.join("workspace"), home.join("alias")).unwrap();
    symlink(home, home.join("books/loop")).unwrap();
    let plan = ok(home, &["plan", "alias/nested/dev", "--home", ".", "--json"]);
    assert_eq!(plan["summary"]["blockedEntries"], 2);
    assert_eq!(plan["summary"]["copyBytes"], 0);
    assert!(plan["entries"].as_array().unwrap().is_empty());
    assert!(!home.join("workspace/nested/dev").exists());
}

#[test]
fn batch_preflights_every_source_and_resumes_without_replacing_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    ok(home, &["simulate"]);
    fs::create_dir(home.join("books")).unwrap();
    fs::write(home.join("books/a"), "abc").unwrap();
    fs::create_dir(home.join("知识库")).unwrap();
    fs::write(home.join("知识库/b"), "def").unwrap();
    let mut args = vec!["batch", "simulator", "demo", "Books", "Knowledge"];
    let preview = ok(home, &args);
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["verified"], false);
    let dest = Path::new(preview["directory"].as_str().unwrap());
    assert!(!dest.exists());

    fs::write(home.join("知识库/.env"), "placeholder").unwrap();
    assert_eq!(ok(home, &args)["ready"], false);
    args.push("--confirm");
    assert!(!invoke(home, &args).status.success());
    assert!(!dest.exists());
    fs::remove_file(home.join("知识库/.env")).unwrap();

    let result = ok(home, &args);
    assert_eq!(result["verified"], true);
    assert!(!invoke(home, &args).status.success());
    args.push("--resume");
    let resumed = ok(home, &args);
    assert_eq!(resumed["reused_files"], 2);
    assert_eq!(resumed["reused_bytes"], 6);
    assert_eq!(fs::read(home.join("books/a")).unwrap(), b"abc");
    let backup = dest.join("Books");
    let path = backup.to_str().unwrap();
    ok(home, &["verify", path]);
    ok(home, &["restore", path, "restored", "--confirm"]);
    assert_eq!(fs::read(home.join("restored/a")).unwrap(), b"abc");
    fs::write(backup.join("a"), "bad").unwrap();
    assert!(!invoke(home, &args).status.success());
    assert_eq!(fs::read(backup.join("a")).unwrap(), b"bad");
}

#[test]
fn batch_rejects_arbitrary_paths_and_duplicate_sources() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    ok(home, &["simulate"]);
    fs::create_dir(home.join("books")).unwrap();
    fs::create_dir(home.join("知识库")).unwrap();
    for (id, name) in [("../x", "Knowledge"), ("id", ".ssh"), ("id", "books")] {
        let args = ["batch", "simulator", id, "Books", name, "--confirm"];
        assert!(!invoke(home, &args).status.success());
    }
}

#[test]
fn self_test_does_not_use_the_callers_home_or_simulator() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::create_dir(home.join("books")).unwrap();
    fs::write(home.join("books/.env"), "leave this alone").unwrap();
    fs::write(home.join("simulator"), "unchanged").unwrap();
    let result = ok(home, &["self-test"]);
    assert_eq!(result["self_test"], "passed");
    assert_eq!(result["physical_disk_tested"], false);
    assert_eq!(result["reused_files"], 1);
    assert_eq!(result["restored_directories"], 2);
    assert_eq!(fs::read(home.join("simulator")).unwrap(), b"unchanged");
    let original = fs::read(home.join("books/.env")).unwrap();
    assert_eq!(original, b"leave this alone");
    assert_eq!(fs::read_dir(home).unwrap().count(), 2);
}
