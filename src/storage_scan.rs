use crate::{guard, scanner};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Advice {
    CopyCandidate,
    ReviewRequired,
    KeepLocal,
    CacheRebuildable,
}
use Advice::*;

#[derive(Serialize, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub category: &'static str,
    pub advice: Advice,
    pub bytes: u64,
    pub files: Option<u64>,
    pub skipped: u64,
}
#[derive(Serialize, Debug)]
pub struct Report {
    pub entries: Vec<Entry>,
    pub total_bytes: u64,
    pub candidate_bytes: u64,
    pub partial_entries: usize,
    pub estimated: bool,
}
type Target = (&'static str, &'static str, &'static str, Advice);
// Avoid broad parents (Library, AppData, .cargo, .m2). Credentials and
// configuration must not inherit cache policy.
const TARGETS: &[Target] = &[
    ("Workspace", "workspace", "Projects", CopyCandidate),
    ("Source", "source/repos", "Projects", CopyCandidate),
    (
        "Development",
        "development",
        "SDK and projects",
        ReviewRequired,
    ),
    ("SDK", "sdk", "SDK", ReviewRequired),
    ("NVM", ".nvm", "SDK", ReviewRequired),
    ("Rust toolchains", ".rustup", "SDK", ReviewRequired),
    ("Python environments", "venvs", "SDK", ReviewRequired),
    ("Knowledge", "知识库", "Documents", CopyCandidate),
    ("Books", "books", "Documents", CopyCandidate),
    ("Backups", "backups", "Archives", ReviewRequired),
    (
        "JetBrains Support",
        "Library/Application Support/JetBrains",
        "Settings",
        KeepLocal,
    ),
    (
        "VS Code Support",
        "Library/Application Support/Code",
        "Settings",
        KeepLocal,
    ),
    (
        "JetBrains",
        "AppData/Roaming/JetBrains",
        "Settings",
        KeepLocal,
    ),
    ("Code", "AppData/Roaming/Code", "Settings", KeepLocal),
    ("Codex", ".codex", "AI and credentials", KeepLocal),
    ("Claude Code", ".claude", "AI and credentials", KeepLocal),
    ("Pi", ".pi", "AI and credentials", KeepLocal),
    ("MCP", ".mcp", "AI and credentials", KeepLocal),
    ("Skills", ".agents/skills", "Skills", ReviewRequired),
    ("Codeium", ".codeium", "AI and credentials", KeepLocal),
    ("Docker", ".docker", "Credentials", KeepLocal),
    (
        "Docker Desktop",
        "Library/Containers/com.docker.docker",
        "VM data",
        KeepLocal,
    ),
    ("Docker WSL", "AppData/Local/Docker", "VM data", KeepLocal),
    (
        "Maven repository",
        ".m2/repository",
        "Local artifacts",
        ReviewRequired,
    ),
    (
        "Maven settings",
        ".m2/settings.xml",
        "Credentials",
        KeepLocal,
    ),
    ("Gradle", ".gradle/caches", "Cache", CacheRebuildable),
    ("npm", ".npm/_cacache", "Cache", CacheRebuildable),
    ("npm settings", ".npmrc", "Credentials", KeepLocal),
    (
        "npm (Windows)",
        "AppData/Local/npm-cache/_cacache",
        "Cache",
        CacheRebuildable,
    ),
    ("Cargo", ".cargo/registry", "Cache", CacheRebuildable),
    ("Cargo Git", ".cargo/git", "Cache", CacheRebuildable),
    (
        "Cargo credentials",
        ".cargo/credentials.toml",
        "Credentials",
        KeepLocal,
    ),
    ("Pub", ".pub-cache", "SDK and cache", ReviewRequired),
    (
        "Pub (Windows)",
        "AppData/Local/Pub/Cache",
        "SDK and cache",
        ReviewRequired,
    ),
    ("pip", "Library/Caches/pip", "Cache", CacheRebuildable),
    (
        "pip (Windows)",
        "AppData/Local/pip/Cache",
        "Cache",
        CacheRebuildable,
    ),
    (
        "JetBrains cache",
        "Library/Caches/JetBrains",
        "Cache",
        ReviewRequired,
    ),
    (
        "JetBrains local",
        "AppData/Local/JetBrains",
        "IDE state",
        ReviewRequired,
    ),
    (
        "Xcode DerivedData",
        "Library/Developer/Xcode/DerivedData",
        "Cache",
        CacheRebuildable,
    ),
    (
        "Xcode Archives",
        "Library/Developer/Xcode/Archives",
        "Archives",
        KeepLocal,
    ),
    (
        "WeChat",
        "Library/Containers/com.tencent.xinWeChat",
        "Communication",
        KeepLocal,
    ),
    (
        "WeCom",
        "Library/Containers/com.tencent.WeWorkMac",
        "Communication",
        KeepLocal,
    ),
    (
        "Feishu",
        "Library/Containers/com.bytedance.macos.feishu",
        "Communication",
        KeepLocal,
    ),
];
pub fn home() -> Result<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let path = PathBuf::from(env::var_os(name).context("missing home directory")?);
    ensure!(path.is_absolute(), "invalid home directory");
    guard::directory(&path)
}

// Only identifiers from the live inventory can select a batch source.
pub fn copy_source(home: &Path, name: &str) -> Result<(&'static str, PathBuf)> {
    let &(label, relative, _, _) = TARGETS
        .iter()
        .find(|(n, _, _, a)| *a == CopyCandidate && n.eq_ignore_ascii_case(name))
        .context("select Books, Knowledge, Source or Workspace")?;
    let path = guard::checked(home, Path::new(relative))?;
    Ok((label, guard::directory(&path)?))
}

fn summarize(mut entries: Vec<Entry>, estimated: bool) -> Report {
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let mut report = Report {
        entries,
        total_bytes: 0,
        candidate_bytes: 0,
        partial_entries: 0,
        estimated,
    };
    for e in &report.entries {
        report.total_bytes = report.total_bytes.saturating_add(e.bytes);
        if e.skipped > 0 {
            report.partial_entries += 1
        } else if e.advice == CopyCandidate {
            report.candidate_bytes = report.candidate_bytes.saturating_add(e.bytes)
        }
    }
    report
}

fn size(path: &Path) -> (u64, u64, u64) {
    let (mut bytes, mut files, mut skipped) = (0u64, 0u64, 0u64);
    let mut walk = WalkDir::new(path)
        .follow_root_links(false)
        .follow_links(false)
        .into_iter();
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };
        match fs::symlink_metadata(entry.path()) {
            Ok(m) if guard::linked(&m) => {
                skipped += 1;
                if entry.file_type().is_dir() {
                    walk.skip_current_dir()
                }
            }
            Ok(m) if m.is_dir() => (),
            Ok(m) if m.is_file() => {
                bytes = bytes.saturating_add(m.len());
                files += 1;
            }
            _ => skipped += 1,
        }
    }
    (bytes, files, skipped)
}

pub fn scan(home: &Path, include_system: bool) -> Result<Report> {
    let home = guard::directory(home)?;
    let mut entries = Vec::new();
    for &(name, rel, category, advice) in TARGETS {
        let path = home.join(rel);
        let (bytes, files, skipped) = match guard::checked(&home, Path::new(rel)) {
            Ok(p) => size(&p),
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|x| x.kind() == std::io::ErrorKind::NotFound) =>
            {
                continue
            }
            Err(_) => (0, 0, 1),
        };
        entries.push(Entry {
            name: name.to_owned(),
            path,
            category,
            advice,
            bytes,
            files: Some(files),
            skipped,
        });
    }
    entries.extend(app_entries(&home, include_system));
    Ok(summarize(entries, false))
}

pub fn scan_apps(home: &Path, include_system: bool) -> Result<Report> {
    let home = guard::directory(home)?;
    Ok(summarize(app_entries(&home, include_system), false))
}

fn app_entries(home: &Path, include_system: bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    for path in scanner::applications(home, include_system) {
        let (bytes, files, skipped) = size(&path);
        entries.push(Entry {
            name: scanner::app_name(&path),
            path,
            category: "Application",
            advice: ReviewRequired,
            bytes,
            files: Some(files),
            skipped,
        });
    }
    entries
}

// Import only known du -h rows. Never open a path read from a report.
pub fn audit(input: &str) -> Result<Report> {
    let mut rows = std::collections::BTreeMap::new();
    for line in input.lines() {
        let Some((value, path)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let Some(bytes) = parse_size(value) else {
            continue;
        };
        let path = path.trim();
        let key = if let Some(rest) = path.strip_prefix("/Users/") {
            let Some((_, relative)) = rest.split_once('/') else {
                continue;
            };
            relative
        } else if path.starts_with("/Applications/") {
            path
        } else {
            continue;
        };
        rows.insert(key, bytes);
    }
    let mut entries = Vec::new();
    for &(name, rel, category, advice) in TARGETS {
        if let Some(bytes) = rows.get(rel) {
            entries.push(Entry {
                name: name.into(),
                path: Path::new("~").join(rel),
                category,
                advice,
                bytes: *bytes,
                files: None,
                skipped: 0,
            });
        }
    }
    for (root, child) in [
        (".npm", ".npm/_cacache"),
        (".m2", ".m2/repository"),
        (".cargo", ".cargo/registry"),
    ] {
        if let Some(bytes) = rows.get(root) {
            if !rows.contains_key(child)
                && !(root == ".m2" && rows.contains_key(".m2/settings.xml"))
            {
                entries.push(Entry {
                    name: root.into(),
                    path: Path::new("~").join(root),
                    category: "Mixed settings",
                    advice: KeepLocal,
                    bytes: *bytes,
                    files: None,
                    skipped: 0,
                });
            }
        }
    }
    for (path, bytes) in rows {
        let Some(app) = path.trim_start_matches('/').strip_prefix("Applications/") else {
            continue;
        };
        if app.contains('/') || !app.ends_with(".app") {
            continue;
        }
        let path = if path.starts_with('/') {
            PathBuf::from(path)
        } else {
            Path::new("~").join(path)
        };
        entries.push(Entry {
            name: scanner::app_name(&path),
            path,
            category: "Application",
            advice: ReviewRequired,
            bytes,
            files: None,
            skipped: 0,
        });
    }
    ensure!(!entries.is_empty(), "no recognized Mac storage rows");
    Ok(summarize(entries, true))
}
fn parse_size(value: &str) -> Option<u64> {
    let s = value.trim_end_matches("iB");
    let (n, power) = match s.as_bytes().last()? {
        b'B' => (&s[..s.len() - 1], 0),
        b'K' => (&s[..s.len() - 1], 1),
        b'M' => (&s[..s.len() - 1], 2),
        b'G' => (&s[..s.len() - 1], 3),
        b'T' => (&s[..s.len() - 1], 4),
        _ => return None,
    };
    let result = n.parse::<f64>().ok()? * 1024f64.powi(power);
    (0.0..u64::MAX as f64)
        .contains(&result)
        .then_some(result.round() as u64)
}
pub fn format_bytes(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
        size /= 1024.0;
    }
    format!("{size:.1} PiB")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_just_the_selected_files() {
        let root = tempfile::tempdir().unwrap();
        for rel in [
            "workspace/nested/code",
            ".npm/_cacache/file",
            ".m2/settings.xml",
            ".cargo/credentials.toml",
            ".codex/config.toml",
        ] {
            let p = root.path().join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"hello").unwrap();
        }
        let r = scan(root.path(), false).unwrap();
        assert_eq!(
            (r.entries.len(), r.total_bytes, r.candidate_bytes),
            (5, 25, 5)
        );
        for entry in &r.entries {
            if matches!(entry.category, "Credentials" | "AI and credentials") {
                assert_eq!(entry.advice, KeepLocal);
            }
        }
        assert_eq!(format_bytes(1024), "1.0 KiB");
    }
    #[cfg(unix)]
    #[test]
    fn loops_are_partial_not_migratable() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("workspace");
        fs::create_dir(&p).unwrap();
        fs::write(p.join("file"), [0u8; 256]).unwrap();
        std::os::unix::fs::symlink(&p, p.join("loop")).unwrap();
        let report = scan(root.path(), false).unwrap();
        assert_eq!(
            (
                report.total_bytes,
                report.partial_entries,
                report.candidate_bytes
            ),
            (256, 1, 0)
        );
    }
    #[test]
    fn app_inventory_is_sorted_and_excludes_links_and_other_targets() {
        let root = tempfile::tempdir().unwrap();
        let apps = root.path().join("Applications");
        for (name, data) in [("Small.app", "a"), ("Large.app", "abc")] {
            fs::create_dir_all(apps.join(name)).unwrap();
            fs::write(apps.join(name).join("file"), data).unwrap();
        }
        fs::create_dir(root.path().join("workspace")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(apps.join("Small.app"), apps.join("Alias.app")).unwrap();
        let report = scan_apps(root.path(), false).unwrap();
        assert_eq!(report.entries.len(), 2);
        assert_eq!(report.entries[0].name, "Large");
        assert_eq!(report.total_bytes, 4);
        assert_eq!(report.candidate_bytes, 0);
    }

    #[test]
    fn audit_is_redacted_and_only_counts_leaf_rows() {
        let r=audit(" 3G\t/Users/demo/Applications\n1.5G\t/Users/demo/Applications/IntelliJ IDEA.app\n1G\t/Users/demo/workspace\n1G\t/Users/demo/workspace\n2G\t/Users/demo/.npm\n1G\t/Users/demo/.npm/_cacache").unwrap();
        assert_eq!(
            (r.entries.len(), r.total_bytes, r.candidate_bytes),
            (3, 3584 << 20, 1 << 30)
        );
        assert!(!serde_json::to_string(&r).unwrap().contains("demo"));
        assert!(audit("1G /Users/demo/.ssh").is_err());
    }
}
