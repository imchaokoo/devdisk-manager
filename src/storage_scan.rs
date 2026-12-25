use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataKind { Application, Development, AiEnvironment, Project, Cache, CommunicationData, UserData }
impl DataKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "Application",
            Self::Development => "Development environment",
            Self::AiEnvironment => "AI environment",
            Self::Project => "Project",
            Self::Cache => "Cache",
            Self::CommunicationData => "Communication data",
            Self::UserData => "User data",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationAdvice { CopyCandidate, ReviewRequired, KeepLocal, CacheRebuildable }
impl MigrationAdvice {
    pub fn label(self) -> &'static str {
        match self {
            Self::CopyCandidate => "copy candidate",
            Self::ReviewRequired => "review required",
            Self::KeepLocal => "keep local",
            Self::CacheRebuildable => "rebuildable cache",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StorageEntry {
    pub name: String,
    pub path: PathBuf,
    pub kind: DataKind,
    pub advice: MigrationAdvice,
    pub bytes: u64,
    pub files: u64,
    pub readable: bool,
}

#[derive(Debug, Clone)]
pub struct StorageReport {
    pub entries: Vec<StorageEntry>,
    pub total_bytes: u64,
    pub unreadable_entries: usize,
}

#[derive(Debug, Clone)]
struct ScanTarget { name: &'static str, relative: &'static str, kind: DataKind, advice: MigrationAdvice }

// Keep targets leaf-oriented to avoid counting a parent and its child twice.
// Credentials and chat databases are deliberately marked keep-local/review.
const TARGETS: &[ScanTarget] = &[
    ScanTarget { name: "User Applications", relative: "Applications", kind: DataKind::Application, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Workspace", relative: "workspace", kind: DataKind::Project, advice: MigrationAdvice::CopyCandidate },
    ScanTarget { name: "Development", relative: "development", kind: DataKind::Development, advice: MigrationAdvice::CopyCandidate },
    ScanTarget { name: "Flutter SDK", relative: "development/flutter-3.44.7", kind: DataKind::Development, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "NVM Node installations", relative: ".nvm", kind: DataKind::Development, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Rust toolchains", relative: ".rustup", kind: DataKind::Development, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Gradle cache", relative: ".gradle/caches", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "Python pip cache", relative: "Library/Caches/pip", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "Python virtual environments", relative: "venvs", kind: DataKind::Development, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Knowledge", relative: "知识库", kind: DataKind::UserData, advice: MigrationAdvice::CopyCandidate },
    ScanTarget { name: "Books", relative: "books", kind: DataKind::UserData, advice: MigrationAdvice::CopyCandidate },
    ScanTarget { name: "Backups", relative: "backups", kind: DataKind::UserData, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "JetBrains Support", relative: "Library/Application Support/JetBrains", kind: DataKind::Development, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "VS Code Support", relative: "Library/Application Support/Code", kind: DataKind::Development, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Codex data", relative: ".codex", kind: DataKind::AiEnvironment, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Claude Code data", relative: ".claude", kind: DataKind::AiEnvironment, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Pi data", relative: ".pi", kind: DataKind::AiEnvironment, advice: MigrationAdvice::ReviewRequired },
    ScanTarget { name: "Maven repository cache", relative: ".m2/repository", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "Maven settings and credentials", relative: ".m2/settings.xml", kind: DataKind::Development, advice: MigrationAdvice::KeepLocal },
    ScanTarget { name: "npm cache", relative: ".npm", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "npm credentials", relative: ".npmrc", kind: DataKind::Development, advice: MigrationAdvice::KeepLocal },
    ScanTarget { name: "Cargo registry cache", relative: ".cargo/registry", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "Cargo git cache", relative: ".cargo/git", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "Cargo credentials", relative: ".cargo/credentials.toml", kind: DataKind::Development, advice: MigrationAdvice::KeepLocal },
    ScanTarget { name: "JetBrains cache", relative: "Library/Caches/JetBrains", kind: DataKind::Cache, advice: MigrationAdvice::CacheRebuildable },
    ScanTarget { name: "WeChat data", relative: "Library/Containers/com.tencent.xinWeChat", kind: DataKind::CommunicationData, advice: MigrationAdvice::KeepLocal },
    ScanTarget { name: "WeCom data", relative: "Library/Containers/com.tencent.WeWorkMac", kind: DataKind::CommunicationData, advice: MigrationAdvice::KeepLocal },
    ScanTarget { name: "Feishu data", relative: "Library/Containers/com.bytedance.macos.feishu", kind: DataKind::CommunicationData, advice: MigrationAdvice::KeepLocal },
];

pub fn scan_home() -> StorageReport {
    match env::var_os("HOME") {
        Some(home) => scan_home_at(&PathBuf::from(home)),
        None => StorageReport { entries: Vec::new(), total_bytes: 0, unreadable_entries: 0 },
    }
}

pub fn scan_home_at(home: &Path) -> StorageReport {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let mut unreadable_entries = 0usize;

    for target in TARGETS {
        let path = home.join(target.relative);
        if !path.exists() { continue; }
        let (bytes, files, readable) = directory_size(&path);
        if !readable { unreadable_entries += 1; }
        total_bytes = total_bytes.saturating_add(bytes);
        entries.push(StorageEntry {
            name: target.name.to_string(), path, kind: target.kind, advice: target.advice,
            bytes, files, readable,
        });
    }

    #[cfg(target_os = "macos")]
    {
        let system_apps = PathBuf::from("/Applications");
        if system_apps.exists() {
            let (bytes, files, readable) = directory_size(&system_apps);
            if !readable { unreadable_entries += 1; }
            total_bytes = total_bytes.saturating_add(bytes);
            entries.push(StorageEntry {
                name: "System Applications".into(), path: system_apps, kind: DataKind::Application,
                advice: MigrationAdvice::ReviewRequired, bytes, files, readable,
            });
        }
    }

    StorageReport { entries, total_bytes, unreadable_entries }
}

// Does not follow symlinks, avoiding loops and external-volume double counting.
fn directory_size(root: &Path) -> (u64, u64, bool) {
    let metadata = match fs::symlink_metadata(root) {
        Ok(value) => value,
        Err(_) => return (0, 0, false),
    };
    if metadata.file_type().is_symlink() { return (0, 0, true); }
    if metadata.is_file() { return (metadata.len(), 1, true); }
    if !metadata.is_dir() { return (0, 0, true); }

    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut readable = true;
    let children = match fs::read_dir(root) {
        Ok(value) => value,
        Err(_) => return (0, 0, false),
    };
    for child in children {
        match child {
            Ok(entry) => {
                let (child_bytes, child_files, child_readable) = directory_size(&entry.path());
                bytes = bytes.saturating_add(child_bytes);
                files = files.saturating_add(child_files);
                readable &= child_readable;
            }
            Err(_) => readable = false,
        }
    }
    (bytes, files, readable)
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 { value /= 1024.0; unit += 1; }
    format!("{value:.1} {}", UNITS[unit])
}

pub fn json_report(report: &StorageReport) -> String {
    let mut out = String::from("{\n  \"totalBytes\": ");
    out.push_str(&report.total_bytes.to_string());
    out.push_str(",\n  \"unreadableEntries\": ");
    out.push_str(&report.unreadable_entries.to_string());
    out.push_str(",\n  \"entries\": [");
    for (index, entry) in report.entries.iter().enumerate() {
        if index > 0 { out.push(','); }
        out.push_str("\n    {\n      \"name\": \"");
        out.push_str(&json_escape(&entry.name));
        out.push_str("\",\n      \"path\": \"");
        out.push_str(&json_escape(&entry.path.to_string_lossy()));
        out.push_str("\",\n      \"kind\": \"");
        out.push_str(entry.kind.label());
        out.push_str("\",\n      \"advice\": \"");
        out.push_str(entry.advice.label());
        out.push_str("\",\n      \"bytes\": ");
        out.push_str(&entry.bytes.to_string());
        out.push_str(",\n      \"files\": ");
        out.push_str(&entry.files.to_string());
        out.push_str(",\n      \"readable\": ");
        out.push_str(if entry.readable { "true" } else { "false" });
        out.push_str("\n    }");
    }
    out.push_str("\n  ]\n}\n");
    out
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn temp_dir() -> PathBuf {
        let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        env::temp_dir().join(format!("devdisk-storage-{id}"))
    }

    #[test]
    fn counts_nested_files_and_ignores_symlinks() {
        let root = temp_dir();
        fs::create_dir_all(root.join("workspace/nested")).unwrap();
        fs::write(root.join("workspace/nested/a.bin"), vec![1u8; 1024]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("workspace"), root.join("loop-link")).unwrap();
        let (bytes, files, readable) = directory_size(&root.join("workspace"));
        assert_eq!((bytes, files, readable), (1024, 1, true));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn byte_format_is_human_readable() { assert_eq!(format_bytes(1024), "1.0 KiB"); }

    #[test]
    fn scan_home_at_only_returns_existing_targets() {
        let root = temp_dir();
        fs::create_dir_all(root.join("workspace")).unwrap();
        fs::write(root.join("workspace/project.txt"), b"hello").unwrap();
        let report = scan_home_at(&root);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].name, "Workspace");
        assert_eq!(report.entries[0].bytes, 5);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn sensitive_credentials_are_never_copy_candidates() {
        let targets = TARGETS.iter().filter(|target| target.name.contains("credentials"));
        for target in targets {
            assert_eq!(target.advice, MigrationAdvice::KeepLocal);
        }
    }

    #[test]
    fn sdk_and_cache_targets_are_distinguished() {
        let flutter = TARGETS.iter().find(|target| target.name == "Flutter SDK").unwrap();
        let gradle = TARGETS.iter().find(|target| target.name == "Gradle cache").unwrap();
        assert_eq!(flutter.advice, MigrationAdvice::ReviewRequired);
        assert_eq!(gradle.advice, MigrationAdvice::CacheRebuildable);
    }

    #[test]
    fn json_report_escapes_paths() {
        let report = StorageReport {
            entries: vec![StorageEntry { name: "a\"b".into(), path: PathBuf::from("/tmp/a\\b"),
                kind: DataKind::Project, advice: MigrationAdvice::CopyCandidate,
                bytes: 1, files: 1, readable: true }],
            total_bytes: 1, unreadable_entries: 0,
        };
        let json = json_report(&report);
        assert!(json.contains("a\\\"b"));
        assert!(json.contains("/tmp/a\\\\b"));
    }
}
