//! Read-only inventory of AI coding tools and their known configuration locations.
//! This module never parses secrets, launches tools, or follows symlinks.
use anyhow::Result;
use serde::Serialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize)]
struct Entry {
    tool: &'static str,
    installed: bool,
    config_files: Vec<FileEntry>,
    asset_directories: Vec<DirectoryEntry>,
}

#[derive(Debug, Serialize)]
struct FileEntry {
    kind: &'static str,
    path: PathBuf,
    status: &'static str,
    bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
struct DirectoryEntry {
    kind: &'static str,
    path: PathBuf,
    status: &'static str,
    entries: Option<usize>,
}

fn inspect_file(kind: &'static str, path: PathBuf) -> FileEntry {
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => FileEntry {
            kind,
            path,
            status: "symlink_skipped",
            bytes: None,
        },
        Ok(meta) if meta.is_file() => FileEntry {
            kind,
            path,
            status: "present",
            bytes: Some(meta.len()),
        },
        Ok(_) => FileEntry {
            kind,
            path,
            status: "not_a_file",
            bytes: None,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileEntry {
            kind,
            path,
            status: "missing",
            bytes: None,
        },
        Err(_) => FileEntry {
            kind,
            path,
            status: "unreadable",
            bytes: None,
        },
    }
}

fn inspect_dir(kind: &'static str, path: PathBuf) -> DirectoryEntry {
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => DirectoryEntry {
            kind,
            path,
            status: "symlink_skipped",
            entries: None,
        },
        Ok(meta) if meta.is_dir() => {
            let count = fs::read_dir(&path)
                .ok()
                .map(|it| it.filter_map(|entry| entry.ok()).count());
            DirectoryEntry {
                kind,
                path,
                status: "present",
                entries: count,
            }
        }
        Ok(_) => DirectoryEntry {
            kind,
            path,
            status: "not_a_directory",
            entries: None,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DirectoryEntry {
            kind,
            path,
            status: "missing",
            entries: None,
        },
        Err(_) => DirectoryEntry {
            kind,
            path,
            status: "unreadable",
            entries: None,
        },
    }
}

fn home() -> Result<PathBuf> {
    if let Some(path) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")) {
        return Ok(PathBuf::from(path));
    }
    Ok(env::current_dir()?)
}

fn entry(
    tool: &'static str,
    config_paths: Vec<(&'static str, PathBuf)>,
    dirs: Vec<(&'static str, PathBuf)>,
) -> Entry {
    let config_files: Vec<_> = config_paths
        .into_iter()
        .map(|(kind, path)| inspect_file(kind, path))
        .collect();
    let asset_directories: Vec<_> = dirs
        .into_iter()
        .map(|(kind, path)| inspect_dir(kind, path))
        .collect();
    let installed = config_files.iter().any(|f| f.status == "present")
        || asset_directories.iter().any(|d| d.status == "present");
    Entry {
        tool,
        installed,
        config_files,
        asset_directories,
    }
}

/// Inventory known paths only. No config contents or environment values are read.
pub fn scan() -> Result<Vec<Entry>> {
    let home = home()?;
    let pi = home.join(".pi/agent");
    let codex = home.join(".codex");
    let claude = home.join(".claude");
    let pi_skills = pi.join("skills");
    let codex_skills = codex.join("skills");
    let claude_skills = claude.join("skills");

    let entries = vec![
        entry(
            "pi",
            vec![
                ("settings", pi.join("settings.json")),
                ("mcp_config", pi.join("mcp.json")),
            ],
            vec![("extensions", pi.join("extensions")), ("skills", pi_skills)],
        ),
        entry(
            "codex",
            vec![("config", codex.join("config.toml"))],
            vec![("skills", codex_skills)],
        ),
        entry(
            "claude_code",
            vec![
                ("settings", claude.join("settings.json")),
                ("mcp_config", claude.join("mcp.json")),
            ],
            vec![
                ("skills", claude_skills),
                ("commands", claude.join("commands")),
            ],
        ),
    ];
    Ok(entries)
}

/// Print a concise human-readable inventory without exposing configuration contents.
pub fn display() -> Result<()> {
    for tool in scan()? {
        println!(
            "{}  {}",
            tool.tool,
            if tool.installed {
                "已发现"
            } else {
                "未发现"
            }
        );
        for file in tool.config_files {
            println!(
                "  文件/{:<12} {:<16} {}",
                file.kind,
                file.status,
                file.path.display()
            );
        }
        for dir in tool.asset_directories {
            println!(
                "  目录/{:<12} {:<16} {}{}",
                dir.kind,
                dir.status,
                dir.path.display(),
                dir.entries
                    .map(|n| format!("（{n} 项）"))
                    .unwrap_or_default()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn inventory_reports_missing_paths_without_creating_them() {
        let root = std::env::temp_dir().join(format!(
            "devdisk-ai-scan-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = inspect_file("config", root.join("config.toml"));
        assert_eq!(file.status, "missing");
        assert!(!root.exists());
    }

    #[test]
    fn inventory_does_not_follow_symlinks() {
        let root = std::env::temp_dir().join(format!(
            "devdisk-ai-link-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let target = root.join("target");
        fs::write(&target, "secret").unwrap();
        let link = root.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&target, &link).unwrap();
        let file = inspect_file("config", link);
        assert_eq!(file.status, "symlink_skipped");
        let _ = fs::remove_dir_all(root);
    }
}
