//! Read-only inspection of known AI home redirects. Never follows a local link.
use crate::{guard, manifest, storage_scan};
use anyhow::{bail, ensure, Result};
use serde::Serialize;
use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

pub mod actions;
pub mod skills;

const TOOLS: [(&str, &str, &str); 3] = [
    ("codex", ".codex", "Codex"),
    ("pi", ".pi", "Pi"),
    ("claude_code", ".claude", "Claude"),
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RootInfo {
    path: PathBuf,
    canonical: Option<PathBuf>,
    status: &'static str,
    disk_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    layout: &'static str,
    path: PathBuf,
    status: &'static str,
}

#[derive(Debug, Serialize)]
struct Backup {
    path: PathBuf,
    status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolReport {
    tool: &'static str,
    local: PathBuf,
    status: &'static str,
    link_target: Option<PathBuf>,
    matched_layout: Option<&'static str>,
    candidates: Vec<Candidate>,
    backups: Vec<Backup>,
    backup_count: usize,
    backup_scan_complete: bool,
    next_action: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    root: RootInfo,
    profile: String,
    tools: Vec<ToolReport>,
}

fn profile(requested: Option<&str>) -> Result<&str> {
    let name = match requested {
        Some(value) => value,
        None => match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "mac-arm64",
            ("macos", "x86_64") => "mac-x64",
            ("windows", "x86_64") => "windows-x64",
            _ => bail!("unsupported host; specify --profile for read-only inspection"),
        },
    };
    manifest::profile_path(Path::new(""), name)?;
    Ok(name)
}

fn inspect_root(root: &Path, profile: &str) -> Result<RootInfo> {
    ensure!(root.is_absolute(), "DevDisk root must be an absolute path");
    ensure!(
        !root.components().any(|c| matches!(c, Component::ParentDir)),
        "DevDisk root must not contain parent traversal"
    );
    let mut result = RootInfo {
        path: root.to_owned(),
        canonical: None,
        status: "unavailable",
        disk_id: None,
    };
    let meta = match fs::symlink_metadata(root) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(result),
        Err(_) => {
            result.status = "unreadable";
            return Ok(result);
        }
        Ok(meta) => meta,
    };
    if guard::linked(&meta) || !meta.is_dir() {
        result.status = "unsafe_root";
        return Ok(result);
    }
    let canonical = guard::directory(root)?;
    result.status = match fs::symlink_metadata(canonical.join(manifest::MARKER)) {
        Err(error) if error.kind() == ErrorKind::NotFound => "unregistered",
        Err(_) => "marker_unreadable",
        Ok(_) => match manifest::Disk::open(&canonical) {
            Ok(disk) => {
                result.disk_id = Some(disk.marker.disk_id);
                if disk.marker.role.supports(profile) {
                    "registered"
                } else {
                    "incompatible_role"
                }
            }
            Err(_) => "invalid_marker",
        },
    };
    result.canonical = Some(canonical);
    Ok(result)
}

// Check only the predetermined directory chain, never its contents.
fn directory_state(root: &Path, relative: &Path) -> &'static str {
    let mut current = root.to_owned();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return "unsafe_path";
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Err(error) if error.kind() == ErrorKind::NotFound => return "missing",
            Err(_) => return "unreadable",
            Ok(meta) if guard::linked(&meta) => return "blocked_link",
            Ok(meta) if !meta.is_dir() => return "not_directory",
            Ok(_) => {}
        }
    }
    "directory"
}

fn candidates(root: &RootInfo, profile: &str, folder: &str) -> Result<Vec<Candidate>> {
    let ai = Path::new("AI").join(folder).join("Home");
    let mut layouts = vec![(
        "platform",
        manifest::profile_path(Path::new(""), profile)?.join(&ai),
    )];
    if profile.starts_with("mac-") {
        layouts.push(("legacy_mac", ai));
    }
    Ok(layouts
        .into_iter()
        .map(|(layout, relative)| Candidate {
            layout,
            path: root.path.join(&relative),
            status: root
                .canonical
                .as_deref()
                .map_or("not_checked", |base| directory_state(base, &relative)),
        })
        .collect())
}

fn same_absolute_path(left: &Path, right: &Path) -> bool {
    left.is_absolute()
        && right.is_absolute()
        && crate::session::exported(left) == crate::session::exported(right)
}

fn matches_candidate(root: &RootInfo, candidate: &Candidate, target: &Path) -> bool {
    if !target.is_absolute() {
        return false;
    }
    // Compare literal absolute paths; never canonicalize arbitrary links.
    same_absolute_path(target, &candidate.path)
        || root.canonical.as_ref().is_some_and(|base| {
            candidate
                .path
                .strip_prefix(&root.path)
                .is_ok_and(|relative| same_absolute_path(target, &base.join(relative)))
        })
}

fn inspect_link(
    root: &RootInfo,
    candidates: &[Candidate],
    target: &Path,
) -> (&'static str, Option<&'static str>, &'static str) {
    if !target.is_absolute() {
        return ("relative_link", None, "review_link_manually");
    }
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| matches_candidate(root, candidate, target))
    else {
        return ("unexpected_link", None, "review_link_manually");
    };
    let state = match candidate.status {
        "not_checked" if root.status == "unavailable" => "root_unavailable",
        "not_checked" => "root_blocked",
        "missing" => "target_missing",
        "directory" if root.status == "registered" => "link_matches_registered_root",
        "directory" if root.status == "unregistered" => "link_matches_unregistered_root",
        "directory" => "root_identity_unverified",
        _ => "target_blocked",
    };
    let action = match state {
        "link_matches_registered_root" => "verify_runtime_before_cleanup",
        "link_matches_unregistered_root" => "verify_volume_identity_and_runtime",
        "root_unavailable" => "check_expected_volume",
        "target_missing" => "check_preserved_backup_without_overwriting",
        _ => "review_link_manually",
    };
    (state, Some(candidate.layout), action)
}

fn list_backups(home: &Path, local: &str) -> (Vec<Backup>, usize, bool) {
    let prefix = format!("{local}.backup-");
    let mut backups = Vec::new();
    let mut complete = true;
    if let Ok(entries) = fs::read_dir(home) {
        for entry in entries {
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with(&prefix) || name.len() == prefix.len() {
                continue;
            }
            let path = entry.path();
            let status = match fs::symlink_metadata(&path) {
                Ok(meta) if guard::linked(&meta) => "linked_skipped",
                Ok(meta) if meta.is_dir() => "directory",
                Ok(_) => "not_directory",
                Err(_) => "unreadable",
            };
            backups.push(Backup { path, status });
        }
    } else {
        complete = false;
    }
    backups.sort_by(|a, b| a.path.cmp(&b.path));
    let count = backups.len();
    backups.truncate(32);
    (backups, count, complete)
}

fn inspect(home: &Path, root: &Path, profile: &str) -> Result<Report> {
    let root = inspect_root(root, profile)?;
    let mut tools = Vec::new();
    for (tool, local, folder) in TOOLS {
        let local_path = home.join(local);
        let candidates = candidates(&root, profile, folder)?;
        let mut link_target = None;
        let (status, matched_layout, next_action) = match fs::symlink_metadata(&local_path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                ("local_missing", None, "review_existing_ssd_data")
            }
            Err(_) => ("local_unreadable", None, "review_permissions"),
            Ok(meta) if guard::linked(&meta) => match fs::read_link(&local_path) {
                Ok(target) => {
                    let result = inspect_link(&root, &candidates, &target);
                    link_target = Some(target);
                    result
                }
                Err(_) => ("unreadable_link", None, "review_link_manually"),
            },
            Ok(meta) if meta.is_dir() => ("local_directory", None, "preview_migration"),
            Ok(_) => ("local_not_directory", None, "review_local_path"),
        };
        let (backups, backup_count, backup_scan_complete) = list_backups(home, local);
        tools.push(ToolReport {
            tool,
            local: local_path,
            status,
            link_target,
            matched_layout,
            candidates,
            backups,
            backup_count,
            backup_scan_complete,
            next_action,
        });
    }
    Ok(Report {
        root,
        profile: profile.to_owned(),
        tools,
    })
}

/// Read-only AI home audit; works even if the expected SSD is absent.
pub fn run(root: &Path, requested_profile: Option<&str>, json: bool) -> Result<()> {
    let report = inspect(&storage_scan::home()?, root, profile(requested_profile)?)?;
    if json {
        return crate::output::json(&report);
    }
    println!(
        "开发盘：{}  {}  {}",
        report.root.path.display(),
        report.root.status,
        report.root.disk_id.as_deref().unwrap_or("-")
    );
    println!("平台：{}", report.profile);
    for tool in &report.tools {
        println!("\n{}  {}", tool.tool, tool.status);
        println!("  本机：{}", tool.local.display());
        if let Some(target) = &tool.link_target {
            println!("  链接：{}", target.display());
        }
        for candidate in &tool.candidates {
            println!(
                "  {:<12} {:<18} {}",
                candidate.layout,
                candidate.status,
                candidate.path.display()
            );
        }
        println!(
            "  本机备份候选：{}（仅列出前 32 项，扫描完整：{}）",
            tool.backup_count, tool.backup_scan_complete
        );
        for backup in &tool.backups {
            println!("    {}  {}", backup.status, backup.path.display());
        }
        println!("  建议：{}", tool.next_action);
    }
    println!("\n只读检查完成。未读取配置正文、运行工具或修改任何文件。");
    println!("路径匹配不代表运行验收通过，也不证明物理 SSD 身份。");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(source: &Path, destination: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(source, destination).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(source, destination).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn ordinary_and_verbatim_windows_paths_match() {
        assert!(same_absolute_path(
            Path::new(r"C:\DevDisk\AI\Codex\Home"),
            Path::new(r"\\?\C:\DevDisk\AI\Codex\Home")
        ));
        assert!(!same_absolute_path(
            Path::new(r"C:\DevDisk\AI\Pi\Home"),
            Path::new(r"\\?\C:\DevDisk\AI\Codex\Home")
        ));
    }

    #[test]
    fn legacy_link_is_recognized_and_backup_is_preserved() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let root = tmp.path().join("disk");
        let target = root.join("AI/Codex/Home");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::create_dir(home.join(".codex.backup-1")).unwrap();
        fs::write(target.join("config.toml"), b"private").unwrap();
        link(&target, &home.join(".codex"));
        let report = inspect(&home, &root, "mac-arm64").unwrap();
        assert_eq!(report.root.status, "unregistered");
        assert_eq!(report.tools[0].status, "link_matches_unregistered_root");
        assert_eq!(report.tools[0].matched_layout, Some("legacy_mac"));
        assert_eq!(report.tools[0].backup_count, 1);
        assert_eq!(report.tools[1].status, "local_missing");
        assert_eq!(fs::read(target.join("config.toml")).unwrap(), b"private");
        assert!(home.join(".codex.backup-1").is_dir());
    }

    #[test]
    fn unplugged_root_and_unexpected_link_are_distinct() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let root = tmp.path().join("not-connected");
        let outside = tmp.path().join("other");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&outside).unwrap();
        link(&root.join("AI/Codex/Home"), &home.join(".codex"));
        link(&outside, &home.join(".pi"));
        let report = inspect(&home, &root, "mac-arm64").unwrap();
        assert_eq!(report.root.status, "unavailable");
        assert_eq!(report.tools[0].status, "root_unavailable");
        assert_eq!(report.tools[1].status, "unexpected_link");
        assert!(!root.exists());
    }

    #[test]
    fn links_inside_ssd_candidate_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let root = tmp.path().join("disk");
        let outside = tmp.path().join("elsewhere");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(outside.join("Codex/Home")).unwrap();
        link(&outside, &root.join("AI"));
        link(&root.join("AI/Codex/Home"), &home.join(".codex"));
        let report = inspect(&home, &root, "mac-arm64").unwrap();
        assert_eq!(report.tools[0].status, "target_blocked");
        assert_eq!(report.tools[0].candidates[1].status, "blocked_link");
    }

    #[test]
    fn platform_layout_identifies_registered_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let root = tmp.path().join("disk");
        fs::create_dir(&home).unwrap();
        manifest::Disk::init(&root, manifest::Role::Simulation).unwrap();
        let target = root.join("DevWin/windows-x64/AI/Pi/Home");
        fs::create_dir_all(&target).unwrap();
        link(&target, &home.join(".pi"));
        fs::create_dir(home.join(".codex")).unwrap();
        let report = inspect(&home, &root, "windows-x64").unwrap();
        assert_eq!(report.root.status, "registered");
        assert!(report.root.disk_id.is_some());
        assert_eq!(report.tools[0].status, "local_directory");
        assert_eq!(report.tools[1].status, "link_matches_registered_root");
        assert_eq!(report.tools[1].matched_layout, Some("platform"));
        assert_eq!(report.tools[1].candidates.len(), 1);
    }
}
