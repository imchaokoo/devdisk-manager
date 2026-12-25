use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataKind {
    Application,
    Development,
    AiEnvironment,
    Project,
    Cache,
    CommunicationData,
    UserData,
}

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
pub enum MigrationAdvice {
    CopyCandidate,
    ReviewRequired,
    KeepLocal,
    CacheRebuildable,
}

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
struct ScanTarget {
    name: &'static str,
    relative: &'static str,
    kind: DataKind,
    advice: MigrationAdvice,
}

// Targets are intentionally non-overlapping. For example, Library is not
// counted as one entry because its Application Support, Caches and Containers
// children have different migration risks.
const TARGETS: &[ScanTarget] = &[
    ScanTarget {
        name: "Applications",
        relative: "Applications",
        kind: DataKind::Application,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "Workspace",
        relative: "workspace",
        kind: DataKind::Project,
        advice: MigrationAdvice::CopyCandidate,
    },
    ScanTarget {
        name: "Development",
        relative: "development",
        kind: DataKind::Development,
        advice: MigrationAdvice::CopyCandidate,
    },
    ScanTarget {
        name: "Knowledge",
        relative: "知识库",
        kind: DataKind::UserData,
        advice: MigrationAdvice::CopyCandidate,
    },
    ScanTarget {
        name: "Books",
        relative: "books",
        kind: DataKind::UserData,
        advice: MigrationAdvice::CopyCandidate,
    },
    ScanTarget {
        name: "Backups",
        relative: "backups",
        kind: DataKind::UserData,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "JetBrains Support",
        relative: "Library/Application Support/JetBrains",
        kind: DataKind::Development,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "VS Code Support",
        relative: "Library/Application Support/Code",
        kind: DataKind::Development,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "Codex",
        relative: ".codex",
        kind: DataKind::AiEnvironment,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "Claude Code",
        relative: ".claude",
        kind: DataKind::AiEnvironment,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "Pi",
        relative: ".pi",
        kind: DataKind::AiEnvironment,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "Maven repository",
        relative: ".m2",
        kind: DataKind::Development,
        advice: MigrationAdvice::CacheRebuildable,
    },
    ScanTarget {
        name: "npm cache",
        relative: ".npm",
        kind: DataKind::Cache,
        advice: MigrationAdvice::CacheRebuildable,
    },
    ScanTarget {
        name: "Cargo registry and cache",
        relative: ".cargo",
        kind: DataKind::Development,
        advice: MigrationAdvice::ReviewRequired,
    },
    ScanTarget {
        name: "JetBrains cache",
        relative: "Library/Caches/JetBrains",
        kind: DataKind::Cache,
        advice: MigrationAdvice::CacheRebuildable,
    },
    ScanTarget {
        name: "WeChat data",
        relative: "Library/Containers/com.tencent.xinWeChat",
        kind: DataKind::CommunicationData,
        advice: MigrationAdvice::KeepLocal,
    },
    ScanTarget {
        name: "WeCom data",
        relative: "Library/Containers/com.tencent.WeWorkMac",
        kind: DataKind::CommunicationData,
        advice: MigrationAdvice::KeepLocal,
    },
    ScanTarget {
        name: "Feishu data",
        relative: "Library/Containers/com.bytedance.macos.feishu",
        kind: DataKind::CommunicationData,
        advice: MigrationAdvice::KeepLocal,
    },
];

pub fn scan_home() -> StorageReport {
    let home = match env::var_os("HOME") {
        Some(value) => PathBuf::from(value),
        None => {
            return StorageReport {
                entries: Vec::new(),
                total_bytes: 0,
                unreadable_entries: 0,
            }
        }
    };
    scan_home_at(&home, cfg!(target_os = "macos"))
}

pub fn scan_home_at(home: &Path, include_system: bool) -> StorageReport {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let mut unreadable_entries = 0usize;

    for target in TARGETS {
        // "Applications" is scanned separately for ~/Applications only when it exists.
        let path = home.join(target.relative);
        if !path.exists() {
            continue;
        }
        let (bytes, files, readable) = directory_size(&path);
        if !readable {
            unreadable_entries += 1;
        }
        total_bytes = total_bytes.saturating_add(bytes);
        entries.push(StorageEntry {
            name: target.name.to_string(),
            path,
            kind: target.kind,
            advice: target.advice,
            bytes,
            files,
            readable,
        });
    }

    // System-wide macOS applications live outside the home directory.
    if include_system {
        let system_apps = PathBuf::from("/Applications");
        if system_apps.exists() {
            let (bytes, files, readable) = directory_size(&system_apps);
            if !readable {
                unreadable_entries += 1;
            }
            total_bytes = total_bytes.saturating_add(bytes);
            entries.push(StorageEntry {
                name: "System Applications".to_string(),
                path: system_apps,
                kind: DataKind::Application,
                advice: MigrationAdvice::ReviewRequired,
                bytes,
                files,
                readable,
            });
        }
    }

    StorageReport {
        entries,
        total_bytes,
        unreadable_entries,
    }
}

// Does not follow symlinks, preventing loops and avoiding counting external volumes.
fn directory_size(root: &Path) -> (u64, u64, bool) {
    let metadata = match fs::symlink_metadata(root) {
        Ok(value) => value,
        Err(_) => return (0, 0, false),
    };
    if metadata.file_type().is_symlink() {
        return (0, 0, true);
    }
    if metadata.is_file() {
        return (metadata.len(), 1, true);
    }
    if !metadata.is_dir() {
        return (0, 0, true);
    }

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
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("devdisk-storage-{id}"))
    }

    #[test]
    fn counts_nested_files_and_ignores_symlinks() {
        let root = temp_dir();
        fs::create_dir_all(root.join("workspace/nested")).unwrap();
        fs::write(root.join("workspace/nested/a.bin"), vec![1u8; 1024]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("workspace"), root.join("workspace/loop-link"))
            .unwrap();

        let (bytes, files, readable) = directory_size(&root.join("workspace"));
        assert_eq!(bytes, 1024);
        assert_eq!(files, 1);
        assert!(readable);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn byte_format_is_human_readable() {
        assert_eq!(format_bytes(1024), "1.0 KiB");
    }

    #[test]
    fn scan_home_at_only_returns_existing_targets() {
        let root = temp_dir();
        fs::create_dir_all(root.join("workspace")).unwrap();
        fs::write(root.join("workspace/project.txt"), b"hello").unwrap();
        let report = scan_home_at(&root, false);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].name, "Workspace");
        assert_eq!(report.entries[0].bytes, 5);
        let _ = fs::remove_dir_all(root);
    }
}
