use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn invoke(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_devdisk-manager"))
        .current_dir(home)
        .env("HOME", home)
        .env("USERPROFILE", home)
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

fn reject(home: &Path, args: &[&str]) {
    assert!(!invoke(home, args).status.success(), "{args:?}");
}

fn executable(path: &Path, message: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    if cfg!(windows) {
        // Header fixture only. Windows tests query the environment using cmd.exe.
        let mut bytes = [0; 128];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 80;
        bytes[80..86].copy_from_slice(b"PE\0\0\x64\x86");
        fs::write(path, bytes).unwrap();
    } else {
        fs::write(path, format!("#!/bin/sh\necho {message}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

fn jdk(home: &Path, name: &str) {
    let root = home.join(name).join("Contents/Home/bin");
    for tool in ["java", "javac"] {
        let file = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
        executable(&root.join(file), name);
    }
}

#[test]
fn java_import_switch_override_and_reset_are_scoped_to_the_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    ok(home, &["simulate"]);
    for version in ["17", "21"] {
        jdk(home, version);
        let mut args = vec!["sdk", "simulator", "import", "java", version, version];
        let preview = ok(home, &args);
        let dest = Path::new(preview["destination"].as_str().unwrap());
        assert!(!dest.exists());
        assert_eq!(preview["imported"], false);
        args.push("--confirm");
        assert_eq!(ok(home, &args)["imported"], true);
        assert!(home.join(version).join("Contents/Home/bin").is_dir());
        reject(home, &args);
        let verify = ["sdk", "simulator", "verify", "jdk", version];
        assert_eq!(ok(home, &verify)["verified"], true);
    }
    let list = ["sdk", "simulator", "list"];
    let first = ok(home, &list);
    assert_eq!(first["installed"].as_array().unwrap().len(), 2);
    assert!(first["active"]["jdk"].is_null());
    let mut change = vec!["sdk", "simulator", "use", "jdk", "21"];
    assert_eq!(ok(home, &change)["applied"], false);
    assert!(ok(home, &list)["active"]["jdk"].is_null());
    change.push("--confirm");
    assert_eq!(ok(home, &change)["applied"], true);
    let env = ok(home, &["env", "simulator"]);
    assert_eq!(env["sdk_versions"]["jdk"], "21");
    let java = Path::new(env["variables"]["JAVA_HOME"].as_str().unwrap());
    assert!(java.ends_with("SDK/versions/jdk/21"));
    let pin = ["env", "simulator", "--sdk", "jdk=17"];
    assert_eq!(ok(home, &pin)["sdk_versions"]["jdk"], "17");
    let mut args = vec!["run", "simulator", "--confirm", "--sdk", "java=17", "--"];
    if cfg!(windows) {
        args.extend(["cmd.exe", "/D", "/C", "echo %JAVA_HOME%"]);
    } else {
        args.push("java");
    }
    let run = invoke(home, &args);
    assert!(run.status.success(), "{run:?}");
    let out = String::from_utf8(run.stdout).unwrap();
    if cfg!(windows) {
        assert!(Path::new(out.trim()).ends_with("SDK/versions/jdk/17"));
    } else {
        assert_eq!(out.trim(), "17");
    }
    let other = if first["profile"] == "mac-arm64" {
        "mac-x64"
    } else {
        "mac-arm64"
    };
    let second = ok(home, &["env", "simulator", "--profile", other]);
    assert!(second["sdk_versions"]["jdk"].is_null());
    assert_eq!(ok(home, &list)["active"]["jdk"], "21");
    fs::rename(home.join("simulator"), home.join("moved")).unwrap();
    let moved = ok(home, &["env", "moved"]);
    let root = Path::new(moved["variables"]["JAVA_HOME"].as_str().unwrap());
    assert!(root.is_dir());
    fs::write(root.join("tampered"), "extra").unwrap();
    reject(home, &["sdk", "moved", "verify", "jdk", "21"]);
    fs::rename(root, root.with_file_name("removed")).unwrap();
    reject(home, &["env", "moved"]);
    ok(home, &["sdk", "moved", "reset", "jdk", "--confirm"]);
    assert!(ok(home, &["env", "moved"])["sdk_versions"]["jdk"].is_null());
    assert!(root.with_file_name("17").is_dir());
}

#[test]
fn invalid_labels_duplicates_secrets_and_wrong_architecture_cannot_activate() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    ok(home, &["simulate"]);
    jdk(home, "source");
    for version in ["../17", "9/other", "1..0", "21.", "2:secret", "CON", ""] {
        reject(
            home,
            &["sdk", "simulator", "import", "jdk", version, "source"],
        );
    }
    for pin in ["jdk=../../bad", "anything=2", "rust=1.86.0"] {
        reject(home, &["run", "simulator", "--sdk", pin]);
    }
    let double = ["env", "simulator", "--sdk", "jdk=17", "--sdk", "java=21"];
    reject(home, &double);
    let source = home.join("source/Contents/Home");
    fs::write(source.join(".npmrc"), "placeholder").unwrap();
    let args = [
        "sdk",
        "simulator",
        "import",
        "jdk",
        "17",
        "source",
        "--confirm",
    ];
    reject(home, &args);
    fs::remove_file(source.join(".npmrc")).unwrap();
    let file = format!("bin/java{}", std::env::consts::EXE_SUFFIX);
    fs::write(source.join(file), b"\x7fELFwrong-platform").unwrap();
    reject(home, &args);
    let report = ok(home, &["sdk", "simulator", "list"]);
    assert!(report["installed"].as_array().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn node_links_stay_inside_the_package() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    ok(home, &["simulate"]);
    executable(&home.join("node dist/bin/node"), "node");
    executable(&home.join("node dist/lib/npm"), "npm");
    symlink("../lib/npm", home.join("node dist/bin/npm")).unwrap();
    let args = [
        "sdk",
        "simulator",
        "import",
        "node",
        "22",
        "node dist",
        "--confirm",
    ];
    let alias = home.join("node dist/bin/escape");
    symlink("../../simulator", &alias).unwrap();
    reject(home, &args);
    fs::remove_file(&alias).unwrap();
    let report = ok(home, &args);
    assert_eq!(report["links"], 1);
    let dest = Path::new(report["destination"].as_str().unwrap());
    let linked = fs::read_link(dest.join("bin/npm")).unwrap();
    assert_eq!(linked, Path::new("../lib/npm"));
    ok(home, &["sdk", "simulator", "verify", "node", "22"]);
    ok(
        home,
        &["sdk", "simulator", "use", "node", "22", "--confirm"],
    );
    let out = invoke(home, &["run", "simulator", "--confirm", "--", "npm"]);
    assert!(out.status.success());
    assert_eq!(out.stdout, b"npm\n");
}
