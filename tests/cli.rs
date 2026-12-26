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
    assert_eq!(result["process_arch"], std::env::consts::ARCH);
    assert_eq!(result["simulated_reconnect"], "verified");
    assert_eq!(result["physical_disk_tested"], false);
    assert_eq!(result["reused_files"], 1);
    assert_eq!(result["restored_directories"], 2);
    assert_eq!(fs::read(home.join("simulator")).unwrap(), b"unchanged");
    let original = fs::read(home.join("books/.env")).unwrap();
    assert_eq!(original, b"leave this alone");
    assert_eq!(fs::read_dir(home).unwrap().count(), 2);
}

fn ide_support(home: &Path) -> std::path::PathBuf {
    home.join(if cfg!(windows) {
        "AppData/Roaming"
    } else if cfg!(target_os = "macos") {
        "Library/Application Support"
    } else {
        ".config"
    })
}

#[test]
fn settings_and_extensions_across_hosts_then_rollback_without_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let other = home.join("other");
    let source = ide_support(home).join("Code/User");
    let dest = ide_support(&other).join("Code/User");
    let extensions = home.join(".vscode/extensions");
    for path in [&source, &dest, &extensions] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(
        source.join("settings.json"),
        r#"{"editor.fontSize":17,"apiKey":"PRIVATE","editor.wordWrap":"on",}"#,
    )
    .unwrap();
    fs::write(
        extensions.join("extensions.json"),
        r#"[{"identifier":{"id":"RedHat.java"},"version":"1.2.3","path":"PRIVATE"}]"#,
    )
    .unwrap();
    let target = dest.join("settings.json");
    let original = "{ // comment\n\"editor.fontSize\":14,\"local\":\"kept\"}";
    fs::write(&target, original).unwrap();
    let disk = home.join("portable");
    let root = disk.to_str().unwrap();
    ok(home, &["init", root, "--role", "shared"]);
    let preview = ok(home, &["ide", "backup", root, "vscode"]);
    assert_eq!(preview["saved"], false);
    assert_eq!(fs::read_dir(disk.join("Manifests")).unwrap().count(), 0);
    let save = ok(home, &["ide", "backup", root, "vscode", "--confirm"]);
    assert_eq!(save["revision"], preview["revision"]);
    let id = save["revision"].as_str().unwrap();
    let file = disk.join(format!("Manifests/ide-{id}.json"));
    assert!(!fs::read_to_string(&file).unwrap().contains("PRIVATE"));
    assert_eq!(ok(&other, &["ide", "list", root])[0]["revision"], id);
    let diff = ok(&other, &["ide", "diff", root, "vscode", id]);
    assert_eq!(diff["files"]["settings.json"], "merge");
    assert_eq!(diff["plugins"]["missing"]["redhat.java"][0], "1.2.3");
    let install = ["ide", "install", root, id, "redhat.java@1.2.3"];
    assert_eq!(ok(&other, &install)["download"], false);
    assert!(
        !invoke(&other, &["ide", "install", root, id, "redhat.java@1.2.4"])
            .status
            .success()
    );
    let mut args = vec!["ide", "apply", root, "vscode", id, "settings.json"];
    assert_eq!(ok(&other, &args)["changed"], false);
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
    args.push("--confirm");
    let change = ok(&other, &args);
    let undo = change["undo"].as_str().unwrap();
    let applied = fs::read_to_string(&target).unwrap();
    assert!(applied.contains("\"editor.fontSize\":17,\"local\":\"kept\""));
    assert!(applied.contains("// comment"));
    assert_eq!(ok(&other, &args)["changed"], false);
    fs::write(file, "{}").unwrap();
    assert!(!invoke(&other, &args).status.success());
    fs::rename(disk, home.join("offline")).unwrap();
    let rollback = ["ide", "rollback", undo, "--confirm"];
    fs::write(&target, "user edited").unwrap();
    assert!(!invoke(&other, &rollback).status.success());
    assert_eq!(fs::read_to_string(&target).unwrap(), "user edited");
    fs::write(&target, applied).unwrap();
    assert_eq!(ok(&other, &rollback)["changed"], true);
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
}

#[test]
fn jetbrains_schemes_are_selective_and_product_scoped() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let idea = "IntelliJIdea2026.1";
    let older = "IntelliJIdea2025.3";
    let db = "DataGrip2025.3";
    let base = ide_support(home).join("JetBrains");
    for name in [idea, older, db] {
        fs::create_dir_all(base.join(name)).unwrap();
    }
    let src = base.join(idea);
    fs::create_dir(src.join("codestyles")).unwrap();
    let file = "codestyles/Team.xml";
    let body = r#"<code_scheme name="Team"></code_scheme>"#;
    fs::write(src.join(file), body).unwrap();
    fs::write(src.join("codestyles/bad.xml"), "<!DOCTYPE x>").unwrap();
    fs::write(src.join("dataSources.xml"), "PRIVATE").unwrap();
    let plugins = if cfg!(any(windows, target_os = "macos")) {
        src.join("plugins")
    } else {
        home.join(".local/share/JetBrains").join(idea)
    };
    fs::create_dir_all(plugins.join("Sample Plugin")).unwrap();
    let root = "simulator";
    ok(home, &["simulate"]);
    assert_eq!(ok(home, &["ide", "scan"]).as_array().unwrap().len(), 3);
    let save = ok(home, &["ide", "backup", root, idea, "--confirm"]);
    assert_eq!(save["skippedFiles"], 1);
    assert_eq!(save["files"], serde_json::json!([file]));
    assert!(save["plugins"]["Sample Plugin"].is_array());
    let id = save["revision"].as_str().unwrap();
    let target = base.join(older).join(file);
    for (profile, key) in [(db, file), (older, "../evil.xml"), ("../bad", file)] {
        assert!(
            !invoke(home, &["ide", "apply", root, profile, id, key, "--confirm"])
                .status
                .success()
        );
    }
    let mut args = vec!["ide", "apply", root, older, id, file];
    assert_eq!(ok(home, &args)["wouldChange"], true);
    assert!(!target.parent().unwrap().exists());
    args.push("--confirm");
    let change = ok(home, &args);
    let undo = change["undo"].as_str().unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), body);
    ok(home, &["ide", "rollback", undo, "--confirm"]);
    assert!(!target.exists());
    assert_eq!(fs::read_to_string(src.join(file)).unwrap(), body);
}

#[cfg(unix)]
#[test]
fn ide_rejects_linked_host_directories_and_snapshot_files() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let base = ide_support(home).join("Code");
    let elsewhere = home.join("elsewhere");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("settings.json"), r#"{"editor.tabSize":4}"#).unwrap();
    symlink(&elsewhere, base.join("User")).unwrap();
    ok(home, &["simulate"]);
    let args = ["ide", "backup", "simulator", "vscode", "--confirm"];
    assert!(!invoke(home, &args).status.success());
    fs::remove_file(base.join("User")).unwrap();
    fs::rename(elsewhere, base.join("User")).unwrap();
    let saved = ok(home, &args);
    let id = saved["revision"].as_str().unwrap();
    let file = home.join(format!("simulator/Manifests/ide-{id}.json"));
    fs::rename(&file, home.join("other")).unwrap();
    symlink(home.join("other"), file).unwrap();
    assert!(!invoke(home, &["ide", "diff", "simulator", "vscode", id])
        .status
        .success());
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn native_volume_inventory_needs_no_initialized_disk() {
    let home = tempfile::tempdir().unwrap();
    let report = ok(home.path(), &["volumes"]);
    let items = report["volumes"].as_array().unwrap();
    for label in ["DevMac", "DevWin", "Shared"] {
        assert!(items.iter().any(|v| v["label"] == label));
    }
    assert!(!home.path().join("DevDisk").exists());
}

#[test]
fn manual_dev_mac_folders_and_interrupted_creation_are_preserved() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let root = home.join("DevDisk");
    let init = ["init", "DevDisk", "--role", "mac"];
    let preview = ["init", "DevDisk", "--role", "mac", "--preview"];
    assert_eq!(ok(home, &preview)["role"], "mac");
    assert!(!root.exists());
    for name in [
        "Apps", "SDK", "Projects", "Tools", "AI", "Config", "Cache", "Manifest", "Logs",
    ] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    fs::create_dir_all(root.join("DevMac/mac-arm64/SDK")).unwrap();
    fs::write(root.join("SDK/.DS_Store"), b"finder").unwrap();
    let plan = ok(home, &preview);
    assert_eq!(plan["preserve"].as_array().unwrap().len(), 13);
    assert!(!root.join("Manifests").exists());
    assert!(!root.join("devdisk.json").exists());
    let snapshot = ok(home, &init);
    assert_eq!(snapshot, ok(home, &init));
    assert_eq!(snapshot, ok(home, &["validate", "DevDisk"]));
    assert_eq!(fs::read(root.join("SDK/.DS_Store")).unwrap(), b"finder");
    assert!(root.join("DevMac/mac-arm64/SDK").is_dir());
    assert!(root.join("DevMac/mac-x64/Projects").is_dir());
    assert!(!root.join("DevWin").exists());
    fs::remove_dir(root.join("DevMac/mac-x64/Cache")).unwrap();
    assert!(!invoke(home, &["validate", "DevDisk"]).status.success());
    assert!(!invoke(home, &init).status.success());
}

#[test]
fn setup_rejects_populated_placeholders_and_unknown_directories_before_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let root = home.join("DevDisk");
    fs::create_dir_all(root.join("Projects")).unwrap();
    let source = root.join("Projects/keep.txt");
    fs::write(&source, b"untouched").unwrap();
    let init = ["init", "DevDisk", "--role", "mac"];
    assert!(!invoke(home, &init).status.success());
    assert_eq!(fs::read(&source).unwrap(), b"untouched");
    fs::rename(&source, home.join("keep.txt")).unwrap();
    fs::create_dir(root.join("unexpected")).unwrap();
    assert!(!invoke(home, &init).status.success());
    assert!(!root.join("DevMac").exists());
    assert!(!root.join("devdisk.json").exists());
}

#[test]
fn a_sample_survives_a_changed_mount_point_and_requires_a_matching_id() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let disk = ok(home, &["init", "DevDisk", "--role", "shared"]);
    let id = disk["marker"]["diskId"].as_str().unwrap();
    let state = ok(home, &["probe", "DevDisk"]);
    assert_eq!(state["state"], "absent");
    assert!(!invoke(home, &["probe", "DevDisk", "--write", "wrong"])
        .status
        .success());
    assert!(!Path::new(state["file"].as_str().unwrap()).exists());
    let write = ["probe", "DevDisk", "--write", id];
    let created = ok(home, &write);
    assert_eq!(created["state"], "writtenAndVerified");
    assert!(!invoke(home, &write).status.success());
    fs::rename(home.join("DevDisk"), home.join("reconnected")).unwrap();
    let verify = ["probe", "reconnected"];
    let verified = ok(home, &verify);
    assert_eq!(verified["state"], "verified");
    assert_eq!(created["sha256"], verified["sha256"]);
    let path = Path::new(verified["file"].as_str().unwrap());
    let original = fs::read(path).unwrap();
    assert_eq!(original.len(), 1024 * 1024);
    let remove = ["probe", "reconnected", "--remove", id];
    let mut damaged = original.clone();
    damaged[1000] ^= 1;
    fs::write(path, &damaged).unwrap();
    assert!(!invoke(home, &verify).status.success());
    assert!(!invoke(home, &remove).status.success());
    assert_eq!(fs::read(path).unwrap(), damaged);
    fs::write(path, &original).unwrap();
    assert!(
        !invoke(home, &["probe", "reconnected", "--remove", "wrong"])
            .status
            .success()
    );
    assert_eq!(ok(home, &remove)["state"], "removed");
    assert!(!path.exists());
    assert_eq!(ok(home, &verify)["state"], "absent");
}

#[cfg(unix)]
#[test]
fn linked_scaffolds_and_probe_files_are_never_followed() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let root = home.join("DevDisk");
    fs::create_dir(&root).unwrap();
    let outside = home.join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, root.join("DevMac")).unwrap();
    let init = ["init", "DevDisk", "--role", "mac"];
    assert!(!invoke(home, &init).status.success());
    assert!(!outside.join("mac-arm64").exists());
    fs::remove_file(root.join("DevMac")).unwrap();
    let disk = ok(home, &init);
    let id = disk["marker"]["diskId"].as_str().unwrap();
    let file = outside.join("mine");
    fs::write(&file, "mine").unwrap();
    symlink(&file, root.join("Manifests/devdisk-probe-v1.bin")).unwrap();
    for op in ["--remove", "--write"] {
        assert!(!invoke(home, &["probe", "DevDisk", op, id]).status.success());
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn setup_only_previews_native_drives_by_default() {
    let temp = tempfile::tempdir().unwrap();
    let report = ok(temp.path(), &["setup"]);
    assert!(report["ready"].is_array());
    assert!(report["blocked"].is_array());
    assert!(!temp.path().join("DevDisk").exists());
}
