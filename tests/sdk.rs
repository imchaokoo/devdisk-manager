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

#[test]
fn all_tool_layouts_coexist_in_a_single_session() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    ok(home, &["simulate"]);
    let tools = [
        ("node", "bin/node", "node.exe", None),
        ("jdk", "bin/java", "bin/java.exe", Some("JAVA_HOME")),
        ("maven", "bin/mvn", "bin/mvn.cmd", Some("MAVEN_HOME")),
        (
            "gradle",
            "bin/gradle",
            "bin/gradle.bat",
            Some("GRADLE_HOME"),
        ),
        (
            "flutter",
            "bin/flutter",
            "bin/flutter.bat",
            Some("FLUTTER_ROOT"),
        ),
        ("python", "bin/python3", "python.exe", None),
        ("rust", "bin/rustc", "bin/rustc.exe", None),
    ];
    for (name, unix, win, _) in tools {
        let dir = home.join(name);
        let entry = if cfg!(windows) { win } else { unix };
        executable(&dir.join(entry), name);
        if name == "jdk" || name == "rust" {
            let extra = if name == "jdk" { "javac" } else { "cargo" };
            let exe = format!("bin/{extra}{}", std::env::consts::EXE_SUFFIX);
            executable(&dir.join(exe), name);
        }
        let import = ["sdk", "simulator", "import", name, "1", name, "--confirm"];
        ok(home, &import);
        let select = ["sdk", "simulator", "use", name, "1", "--confirm"];
        ok(home, &select);
    }
    let report = ok(home, &["env", "simulator"]);
    for (name, _, _, key) in tools {
        assert_eq!(report["sdk_versions"][name], "1");
        let suffix = Path::new("SDK/versions").join(name).join("1");
        if let Some(key) = key {
            let home = Path::new(report["variables"][key].as_str().unwrap());
            assert!(home.ends_with(&suffix));
        }
        let entry = if cfg!(windows) && matches!(name, "node" | "python") {
            suffix
        } else {
            suffix.join("bin")
        };
        let paths = report["path_prepend"].as_array().unwrap();
        assert!(paths
            .iter()
            .any(|p| Path::new(p.as_str().unwrap()).ends_with(&entry)));
    }
}

#[test]
fn discovery_finds_versioned_home_directories_without_a_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    for (folder, command) in [
        (".nvm/versions/node/v22.22.0", "node"),
        ("development/flutter-3.44.7", "flutter"),
        (".rustup/toolchains/stable", "rustc"),
        (".rustup/toolchains/stable", "cargo"),
    ] {
        let name = match (cfg!(windows), command) {
            (true, "node") => "node.exe".to_owned(),
            (true, "flutter") => "bin/flutter.bat".to_owned(),
            (true, _) => format!("bin/{command}.exe"),
            _ => format!("bin/{command}"),
        };
        executable(&home.join(folder).join(name), command);
    }
    let found = ok(home, &["scan-sdks"]);
    for (tool, dir) in [
        ("node", ".nvm/versions/node/v22.22.0"),
        ("flutter", "development/flutter-3.44.7"),
        ("rust", ".rustup/toolchains/stable"),
    ] {
        let path = home.canonicalize().unwrap().join(dir);
        let items = found[tool].as_array().unwrap();
        assert!(items.iter().any(|p| Path::new(p.as_str().unwrap()) == path));
    }
    assert!(!home.join("simulator").exists());
}

// Hosted target runners provide a trusted JDK. Local test runs never read or
// execute a developer's installed SDK unless the test is explicitly enabled.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn hosted_jdk_compiles_and_runs_from_an_imported_copy() {
    if std::env::var_os("GITHUB_ACTIONS").is_none()
        && std::env::var_os("DEVDISK_TEST_JDK").is_none()
    {
        return;
    }
    let jdk = std::env::var_os("DEVDISK_TEST_JDK")
        .or_else(|| std::env::var_os("JAVA_HOME"))
        .expect("the hosted runner needs JAVA_HOME");
    let jdk = Path::new(&jdk).canonicalize().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    ok(home, &["simulate"]);
    let args = [
        "sdk",
        "simulator",
        "import",
        "jdk",
        "1-test",
        jdk.to_str().unwrap(),
        "--confirm",
    ];
    let imported = ok(home, &args);
    assert!(imported["files"].as_u64().unwrap() > 10);
    let destination = Path::new(imported["destination"].as_str().unwrap());
    let select = ["sdk", "simulator", "use", "jdk", "1-test", "--confirm"];
    ok(home, &select);
    let env = ok(home, &["env", "simulator"]);
    let selected = Path::new(env["variables"]["JAVA_HOME"].as_str().unwrap());
    assert_eq!(selected.canonicalize().unwrap(), destination);
    #[cfg(windows)]
    assert!(!selected.to_string_lossy().starts_with(r"\\?\"));
    assert_ne!(selected, jdk);
    let projects = Path::new(env["variables"]["DEVDISK_PROJECTS"].as_str().unwrap());
    fs::write(
        projects.join("Check.java"),
        r#"import java.nio.file.*;
public class Check {
    public static void main(String[] args) throws Exception {
        Path selected = Paths.get(System.getenv("JAVA_HOME"));
        Path actual = Paths.get(System.getProperty("java.home"));
        if (!Files.isSameFile(selected, actual)) throw new Exception("unexpected JVM");
        System.out.println("devdisk-sdk-ok");
    }
}"#,
    )
    .unwrap();
    for args in [["javac", "Check.java"], ["java", "Check"]] {
        let mut cmd = vec!["run", "simulator", "--confirm", "--"];
        cmd.extend(args);
        let result = invoke(home, &cmd);
        assert!(result.status.success(), "{result:?}");
        if args[0] == "java" {
            let out = String::from_utf8(result.stdout).unwrap();
            assert_eq!(out.trim(), "devdisk-sdk-ok");
        }
    }
    assert!(projects.join("Check.class").is_file());
}
