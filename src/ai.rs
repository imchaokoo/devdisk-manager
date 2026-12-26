//! Read-only inventory of AI coding tools and their known configuration locations.
//! This module never parses secrets, launches tools, or follows symlinks.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Serialize)]
pub struct Entry {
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

#[derive(Debug, Serialize, Clone)]
struct SnapshotFile {
    tool: &'static str,
    kind: &'static str,
    source: PathBuf,
    stored_as: String,
    status: &'static str,
    bytes: Option<u64>,
    sha256: Option<String>,
}

#[derive(Debug, Serialize)]
struct SnapshotManifest {
    schema_version: u32,
    snapshot_id: String,
    platform: String,
    created_unix_ms: u128,
    files: Vec<SnapshotFile>,
}

/// Conservatively reject a whole config file when credential-like markers occur.
/// This is intentionally a deny-list safety net, not a guarantee of secret detection.
fn contains_sensitive_marker(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    [
        "api_key",
        "apikey",
        "access_token",
        "refresh_token",
        "token",
        "client_secret",
        "secret",
        "credential",
        "cookie",
        "password",
        "authorization",
        "private_key",
        "bearer ",
        "sk-",
    ]
    .iter()
    .any(|marker| text.contains(marker))
}

fn host_profile() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("mac-arm64"),
        ("macos", "x86_64") => Ok("mac-x64"),
        ("windows", "x86_64") => Ok("windows-x64"),
        _ => bail!("AI snapshots currently support macOS arm64/x64 and Windows x64 hosts"),
    }
}

/// Preview by default. A confirmed snapshot copies only known config files that pass
/// conservative credential-marker checks. Skills and executable assets are not copied.
pub fn snapshot(root: &Path, confirm: bool) -> Result<()> {
    let disk = crate::manifest::Disk::open(root)?;
    let profile_name = host_profile()?;
    let profile = disk.profile(profile_name)?;
    let home = home()?;

    let candidates = [
        ("pi", "settings", ".pi/agent/settings.json"),
        ("pi", "mcp_config", ".pi/agent/mcp.json"),
        ("codex", "config", ".codex/config.toml"),
        ("claude_code", "settings", ".claude/settings.json"),
        ("claude_code", "mcp_config", ".claude/mcp.json"),
    ];

    let mut payloads: Vec<(SnapshotFile, Vec<u8>)> = Vec::new();
    let mut report = Vec::new();
    for (tool, kind, relative) in candidates {
        let relative_path = Path::new(relative);
        let source = match crate::guard::checked(&home, relative_path) {
            Ok(path) => path,
            Err(_error) if !home.join(relative_path).exists() => {
                report.push(SnapshotFile {
                    tool,
                    kind,
                    source: home.join(relative_path),
                    stored_as: format!(
                        "files/{tool}/{}",
                        relative_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    ),
                    status: "missing",
                    bytes: None,
                    sha256: None,
                });
                continue;
            }
            Err(_) => {
                report.push(SnapshotFile {
                    tool,
                    kind,
                    source: home.join(relative_path),
                    stored_as: format!(
                        "files/{tool}/{}",
                        relative_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    ),
                    status: "unsafe_path",
                    bytes: None,
                    sha256: None,
                });
                continue;
            }
        };
        let bytes = match crate::guard::small_file(&source, 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(_) => {
                report.push(SnapshotFile {
                    tool,
                    kind,
                    source,
                    stored_as: format!(
                        "files/{tool}/{}",
                        relative_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    ),
                    status: "unreadable_or_oversized",
                    bytes: None,
                    sha256: None,
                });
                continue;
            }
        };
        if contains_sensitive_marker(&bytes) {
            report.push(SnapshotFile {
                tool,
                kind,
                source,
                stored_as: format!(
                    "files/{tool}/{}",
                    relative_path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ),
                status: "skipped_sensitive_marker",
                bytes: Some(bytes.len() as u64),
                sha256: None,
            });
            continue;
        }
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let record = SnapshotFile {
            tool,
            kind,
            source,
            stored_as: format!(
                "files/{tool}/{}",
                relative_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            status: "included",
            bytes: Some(bytes.len() as u64),
            sha256: Some(digest),
        };
        payloads.push((record.clone(), bytes));
        report.push(record);
    }

    let created = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let snapshot_id = format!("ai-{created}");
    let base = profile.join("Imports").join("ai-snapshots");
    let destination = base.join(&snapshot_id);
    println!("平台：{profile_name}");
    println!("快照：{}", destination.display());
    for item in &report {
        println!(
            "{:<28} {}",
            format!("{}/{}", item.tool, item.kind),
            item.status
        );
    }
    ensure!(!payloads.is_empty(), "没有可安全备份的配置文件");
    if !confirm {
        println!("当前为预览模式；确认后才会写入开发盘。");
        return Ok(());
    }

    let _ = crate::guard::checked(&profile, Path::new("Imports"))?;
    match fs::symlink_metadata(&base) {
        Ok(meta) => ensure!(
            !crate::guard::linked(&meta) && meta.is_dir(),
            "snapshot destination is not a real directory"
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&base)?,
        Err(error) => return Err(error.into()),
    }
    crate::guard::absent(&destination)?;
    fs::create_dir(&destination)?;
    let files_root = destination.join("files");
    fs::create_dir(&files_root)?;
    for (record, bytes) in &payloads {
        let tool_dir = files_root.join(record.tool);
        if !tool_dir.exists() {
            fs::create_dir(&tool_dir)?;
        }
        let filename = Path::new(&record.stored_as)
            .file_name()
            .context("invalid snapshot filename")?;
        crate::guard::new_file(&tool_dir.join(filename), bytes)?;
    }
    let manifest = SnapshotManifest {
        schema_version: 1,
        snapshot_id,
        platform: profile_name.to_owned(),
        created_unix_ms: created,
        files: report,
    };
    crate::guard::new_file(
        &destination.join("manifest.json"),
        &serde_json::to_vec_pretty(&manifest)?,
    )?;
    println!("快照已创建：{}", destination.display());
    Ok(())
}


#[derive(Debug, Deserialize)]
struct SnapshotManifestView {
    schema_version: u32,
    snapshot_id: String,
    platform: String,
    created_unix_ms: u128,
    files: Vec<SnapshotFileView>,
}

#[derive(Debug, Deserialize)]
struct SnapshotFileView {
    tool: String,
    kind: String,
    stored_as: String,
    status: String,
    bytes: Option<u64>,
    sha256: Option<String>,
}

/// List snapshot manifests without following links or reading config payloads.
pub fn list_snapshots(root: &Path) -> Result<()> {
    let disk = crate::manifest::Disk::open(root)?;
    let profile_name = host_profile()?;
    let profile = disk.profile(profile_name)?;
    let imports = crate::guard::checked(&profile, Path::new("Imports"))?;
    let base = imports.join("ai-snapshots");
    let meta = match fs::symlink_metadata(&base) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("尚无 AI 配置快照。");
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    ensure!(
        !crate::guard::linked(&meta) && meta.is_dir(),
        "snapshot directory is not a real directory"
    );
    let mut snapshots = Vec::new();
    for item in fs::read_dir(&base)? {
        let item = item?;
        let path = item.path();
        let meta = fs::symlink_metadata(&path)?;
        if crate::guard::linked(&meta) || !meta.is_dir() {
            continue;
        }
        let manifest_path = path.join("manifest.json");
        let manifest_bytes = match crate::guard::small_file(&manifest_path, 2 * 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let manifest: SnapshotManifestView = match serde_json::from_slice(&manifest_bytes) {
            Ok(manifest) => manifest,
            Err(_) => continue,
        };
        snapshots.push(manifest);
    }
    snapshots.sort_by_key(|item| item.created_unix_ms);
    if snapshots.is_empty() {
        println!("尚无有效 AI 配置快照。");
        return Ok(());
    }
    for snapshot in snapshots {
        println!(
            "{}  {}  {}",
            snapshot.snapshot_id, snapshot.platform, snapshot.created_unix_ms
        );
        for file in snapshot.files {
            println!(
                "  {}/{}  {:<28} {} bytes  {}",
                file.tool,
                file.kind,
                file.status,
                file.bytes
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".into()),
                file.sha256.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(())
}

fn snapshot_base(root: &Path) -> Result<PathBuf> {
    let disk = crate::manifest::Disk::open(root)?;
    let profile = disk.profile(host_profile()?)?;
    let imports = crate::guard::checked(&profile, Path::new("Imports"))?;
    let base = imports.join("ai-snapshots");
    let meta = fs::symlink_metadata(&base)?;
    ensure!(
        !crate::guard::linked(&meta) && meta.is_dir(),
        "snapshot directory is not a real directory"
    );
    Ok(base)
}

fn load_snapshot(base: &Path, id: &str) -> Result<SnapshotManifestView> {
    ensure!(
        id.starts_with("ai-")
            && id.len() <= 64
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "invalid snapshot ID"
    );
    let dir = crate::guard::checked(base, Path::new(id))?;
    let bytes = crate::guard::small_file(&dir.join("manifest.json"), 2 * 1024 * 1024)?;
    let manifest: SnapshotManifestView = serde_json::from_slice(&bytes)?;
    ensure!(
        manifest.schema_version == 1,
        "unsupported snapshot schema version"
    );
    ensure!(
        manifest.snapshot_id == id,
        "snapshot manifest ID does not match directory"
    );
    Ok(manifest)
}

fn safe_payload_path(stored_as: &str, tool: &str) -> Result<PathBuf> {
    let parts: Vec<_> = stored_as.split('/').collect();
    ensure!(
        parts.len() == 3
            && parts[0] == "files"
            && parts[1] == tool
            && !parts[2].is_empty()
            && parts[2] != "."
            && parts[2] != ".."
            && !parts[2].contains('\\')
            && !parts[2].contains(':'),
        "unsafe snapshot payload path"
    );
    Ok(PathBuf::from(stored_as))
}

fn restore_target(home: &Path, tool: &str, kind: &str) -> Result<PathBuf> {
    let relative = match (tool, kind) {
        ("pi", "settings") => ".pi/agent/settings.json",
        ("pi", "mcp_config") => ".pi/agent/mcp.json",
        ("codex", "config") => ".codex/config.toml",
        ("claude_code", "settings") => ".claude/settings.json",
        ("claude_code", "mcp_config") => ".claude/mcp.json",
        _ => bail!("unsupported AI config entry: {tool}/{kind}"),
    };
    Ok(home.join(relative))
}

/// Verify snapshot payloads and show the exact local targets without writing anything.
pub fn preview_restore(root: &Path, id: &str) -> Result<()> {
    let base = snapshot_base(root)?;
    let snapshot = load_snapshot(&base, id)?;
    ensure!(
        snapshot.platform == host_profile()?,
        "snapshot platform does not match this host"
    );
    let snapshot_dir = crate::guard::checked(&base, Path::new(id))?;
    let home = home()?;
    let mut verified = 0usize;
    let mut create = 0usize;
    let mut replace = 0usize;
    let mut unchanged = 0usize;
    let mut skipped = 0usize;

    println!("AI 配置恢复预览：{}", snapshot.snapshot_id);
    for file in &snapshot.files {
        if file.status != "included" {
            println!(
                "跳过  {}/{}：快照状态为 {}",
                file.tool, file.kind, file.status
            );
            skipped += 1;
            continue;
        }
        let expected = file
            .sha256
            .as_deref()
            .context("included file has no SHA-256")?;
        let payload_relative = safe_payload_path(&file.stored_as, &file.tool)?;
        let payload_path = crate::guard::checked(&snapshot_dir, &payload_relative)?;
        let payload = crate::guard::small_file(&payload_path, 1024 * 1024)?;
        let actual = format!("{:x}", Sha256::digest(&payload));
        ensure!(
            actual == expected,
            "snapshot payload checksum mismatch: {}/{}",
            file.tool,
            file.kind
        );
        verified += 1;

        let target = restore_target(&home, &file.tool, &file.kind)?;
        match fs::symlink_metadata(&target) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                println!("新建  {} -> {}", file.tool, target.display());
                create += 1;
            }
            Err(error) => return Err(error.into()),
            Ok(meta) if crate::guard::linked(&meta) => {
                println!("阻止  {}：目标是符号链接 {}", file.tool, target.display());
                skipped += 1;
            }
            Ok(meta) if meta.is_file() => match crate::guard::small_file(&target, 1024 * 1024) {
                Ok(current) => {
                    let current_hash = format!("{:x}", Sha256::digest(&current));
                    if current_hash == actual {
                        println!("不变  {} -> {}", file.tool, target.display());
                        unchanged += 1;
                    } else {
                        println!(
                            "替换  {} -> {}（恢复前必须备份本机原件）",
                            file.tool,
                            target.display()
                        );
                        replace += 1;
                    }
                }
                Err(_) => {
                    println!("阻止  {}：目标不可读取或超过 1 MiB", target.display());
                    skipped += 1;
                }
            },
            Ok(_) => {
                println!("阻止  {}：目标不是普通文件", target.display());
                skipped += 1;
            }
        }
    }
    println!(
        "校验通过：{verified} · 新建：{create} · 替换：{replace} · 不变：{unchanged} · 跳过：{skipped}"
    );
    println!("本命令仅预览，不会创建目录、备份或修改本机文件。");
    Ok(())
}

/// Compare two snapshot manifests by file status and SHA-256, without restoring files.
pub fn diff_snapshots(root: &Path, left_id: &str, right_id: &str) -> Result<()> {
    let base = snapshot_base(root)?;
    let left = load_snapshot(&base, left_id)?;
    let right = load_snapshot(&base, right_id)?;
    let mut keys = std::collections::BTreeSet::new();
    for file in &left.files {
        keys.insert(format!("{}/{}", file.tool, file.kind));
    }
    for file in &right.files {
        keys.insert(format!("{}/{}", file.tool, file.kind));
    }
    println!("{}  ->  {}", left.snapshot_id, right.snapshot_id);
    for key in keys {
        let a = left
            .files
            .iter()
            .find(|f| format!("{}/{}", f.tool, f.kind) == key);
        let b = right
            .files
            .iter()
            .find(|f| format!("{}/{}", f.tool, f.kind) == key);
        let status = match (a, b) {
            (None, Some(_)) => "新增",
            (Some(_), None) => "移除",
            (Some(a), Some(b)) if a.status != b.status || a.sha256 != b.sha256 => "变化",
            (Some(_), Some(_)) => "未变化",
            (None, None) => continue,
        };
        let sizes = format!(
            "{} -> {} bytes",
            a.and_then(|f| f.bytes)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".into()),
            b.and_then(|f| f.bytes)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".into())
        );
        println!("{status:<8} {key:<32} {sizes}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn credential_markers_cause_whole_file_to_be_skipped() {
        assert!(contains_sensitive_marker(br#"{"api_key":"example"}"#));
        assert!(contains_sensitive_marker(b"authorization: Bearer example"));
        assert!(!contains_sensitive_marker(
            br#"{\"model\":\"example-model\"}"#
        ));
    }

    #[test]
    fn snapshot_payload_paths_reject_traversal_and_wrong_tool() {
        assert!(safe_payload_path("files/pi/settings.json", "pi").is_ok());
        assert!(safe_payload_path("files/pi/../settings.json", "pi").is_err());
        assert!(safe_payload_path("files/codex/config.toml", "pi").is_err());
        assert!(safe_payload_path("files/pi/..\\settings.json", "pi").is_err());
        assert!(safe_payload_path("../files/pi/settings.json", "pi").is_err());
    }

    #[test]
    fn restore_targets_are_fixed_to_known_config_files() {
        let home = Path::new("/tmp/home");
        assert_eq!(
            restore_target(home, "codex", "config").unwrap(),
            home.join(".codex/config.toml")
        );
        assert!(restore_target(home, "unknown", "config").is_err());
    }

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
