use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, serde::Serialize)]
pub struct SoftwareInfo {
    pub name: String,
    pub category: &'static str,
    pub executable: String,
    pub version: Option<String>,
    pub installed: bool,
}

const TOOLS: &[(&str, &str, &str, &[&str])] = &[
    ("Git", "Version control", "git", &["--version"]),
    ("Java", "JVM", "java", &["-version"]),
    ("Maven", "Build tool", "mvn", &["-version"]),
    ("Gradle", "Build tool", "gradle", &["--version"]),
    ("Node.js", "Runtime", "node", &["--version"]),
    ("npm", "Package manager", "npm", &["--version"]),
    ("pnpm", "Package manager", "pnpm", &["--version"]),
    ("Python", "Runtime", "python", &["--version"]),
    ("pip", "Package manager", "pip", &["--version"]),
    ("Rust", "Language toolchain", "rustc", &["--version"]),
    ("Cargo", "Build tool", "cargo", &["--version"]),
    ("Flutter", "Mobile SDK", "flutter", &["--version"]),
    ("Dart", "Language toolchain", "dart", &["--version"]),
    ("Docker", "Container platform", "docker", &["--version"]),
    (
        "kubectl",
        "Container platform",
        "kubectl",
        &["version", "--client"],
    ),
    ("VS Code", "IDE", "code", &["--version"]),
    ("IntelliJ IDEA", "IDE", "idea", &["--version"]),
    ("Codex", "AI CLI", "codex", &["--version"]),
    ("Claude Code", "AI CLI", "claude", &["--version"]),
    ("Pi", "AI CLI", "pi", &["--version"]),
    ("Xcode", "Apple IDE", "xcodebuild", &["-version"]),
    ("PostgreSQL", "Database", "psql", &["--version"]),
    ("MySQL", "Database", "mysql", &["--version"]),
    ("DataGrip", "Database", "datagrip", &["--version"]),
    ("Navicat", "Database", "navicat", &["--version"]),
    ("gh", "GitHub CLI", "gh", &["--version"]),
];

pub fn scan(versions: bool) -> Vec<SoftwareInfo> {
    let mut tools: Vec<_> = TOOLS
        .iter()
        .map(|(name, category, command, version_args)| {
            let executable = resolve_command(command, find_command);
            let version = executable
                .as_ref()
                .filter(|_| versions)
                .and_then(|path| command_version(path, version_args));
            SoftwareInfo {
                name: name.to_string(),
                category,
                installed: executable.is_some(),
                executable: executable.unwrap_or_default(),
                version,
            }
        })
        .collect();
    if let Ok(home) = crate::storage_scan::home() {
        for path in applications(&home, true) {
            tools.push(SoftwareInfo {
                name: app_name(&path),
                category: "Application",
                executable: path.display().to_string(),
                version: app_version(&path),
                installed: true,
            });
        }
    }
    tools
}

fn command_version(executable: &str, args: &[&str]) -> Option<String> {
    use std::io::{Read, Seek};
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let mut file = tempfile::tempfile().ok()?;
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::null())
        .stdout(file.try_clone().ok()?)
        .stderr(file.try_clone().ok()?)
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(4) => {
                std::thread::sleep(Duration::from_millis(30))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    file.rewind().ok()?;
    let mut bytes = Vec::new();
    file.take(4096).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(|s| s.chars().filter(|c| !c.is_control()).take(180).collect())
}

fn resolve_command(command: &str, find: impl Fn(&str) -> Option<String>) -> Option<String> {
    find(command).or_else(|| match command {
        "python" => find("python3"),
        "pip" => find("pip3"),
        _ => None,
    })
}

pub(crate) fn find_command(command: &str) -> Option<String> {
    env::split_paths(&env::var_os("PATH")?).find_map(|dir| {
        if !dir.is_absolute() {
            return None;
        }
        candidate_paths(&dir, command)
            .into_iter()
            .find(|path| is_executable_candidate(path))
            .map(|path| path.to_string_lossy().into_owned())
    })
}

fn candidate_paths(dir: &Path, command: &str) -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut paths = vec![dir.join(command)];
        for ext in extensions.split(';') {
            paths.push(dir.join(format!("{command}{ext}")));
        }
        paths
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![dir.join(command)]
    }
}

fn is_executable_candidate(path: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        path.is_file()
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        path.is_file()
    }
}

pub fn applications(home: &Path, system: bool) -> Vec<PathBuf> {
    let mut roots = vec![home.join("Applications")];
    if system && cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/Applications"));
    }
    let mut apps = Vec::new();
    for root in roots {
        if crate::guard::directory(&root).is_err() {
            continue;
        }
        for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|s| s == "app")
                && e.file_type().is_ok_and(|t| t.is_dir())
            {
                apps.push(e.path());
            }
        }
    }
    if cfg!(windows) {
        let mut bases = vec![home.join("AppData/Local/Programs")];
        if system {
            bases.extend(
                ["ProgramFiles", "ProgramFiles(x86)"]
                    .into_iter()
                    .filter_map(env::var_os)
                    .map(PathBuf::from),
            );
        }
        for base in bases {
            for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                if [
                    "microsoft vs code",
                    "docker",
                    "navicat",
                    "premiumsoft",
                    "intellij",
                    "datagrip",
                    "android studio",
                    "zed",
                ]
                .iter()
                .any(|s| name.starts_with(s))
                {
                    apps.push(e.path());
                } else if name == "jetbrains" && crate::guard::directory(&e.path()).is_ok() {
                    for app in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
                        apps.push(app.path());
                    }
                }
            }
        }
    }
    apps.retain(|p| crate::guard::directory(p).is_ok());
    apps.sort();
    apps.dedup();
    apps
}

pub fn app_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.trim_end_matches(".app").to_owned()
}

fn app_version(path: &Path) -> Option<String> {
    for rel in [
        "Contents/Resources/product-info.json",
        "product-info.json",
        "resources/app/package.json",
    ] {
        if let Ok(data) = crate::guard::small_file(&path.join(rel), 2_000_000) {
            if let Ok(info) = serde_json::from_slice::<serde_json::Value>(&data) {
                if let Some(v) = info["version"].as_str() {
                    return Some(v.chars().take(100).collect());
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("/usr/bin/plutil")
            .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
            .arg(path.join("Contents/Info.plist"))
            .output()
            .ok()?;
        if output.status.success() {
            return Some(
                String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .chars()
                    .take(100)
                    .collect(),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefer_exact_commands_and_fall_back_to_python3_and_pip3() {
        for name in ["python", "pip"] {
            let exact = resolve_command(name, |s| Some(s.to_owned()));
            assert_eq!(exact.as_deref(), Some(name));
            let alias = resolve_command(name, |s| s.ends_with('3').then(|| s.to_owned()));
            assert_eq!(alias, Some(format!("{name}3")));
        }
    }

    #[test]
    fn finds_an_ide_and_its_version_without_executing_it() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("Applications/IntelliJ IDEA.app");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("product-info.json"), r#"{"version":"20.1"}"#).unwrap();
        assert_eq!(applications(tmp.path(), false), vec![path.clone()]);
        assert_eq!(app_version(&path).as_deref(), Some("20.1"));
        assert!(!candidate_paths(Path::new("/tools"), "cargo").is_empty());
    }
}
