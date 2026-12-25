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
