//! Inventory and explicit config restore for AI coding tools.
//! Configuration contents are never printed or executed by this module.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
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
        Ok(meta) if crate::guard::linked(&meta) => FileEntry {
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
        Ok(meta) if crate::guard::linked(&meta) => DirectoryEntry {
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
    crate::storage_scan::home()
}

fn ancestor_status(home: &Path, path: &Path) -> Option<&'static str> {
    let Ok(relative) = path.strip_prefix(home) else {
        return Some("unsafe_path");
    };
    let Some(relative) = relative.parent() else {
        return Some("unsafe_path");
    };
    let mut parent = home.to_owned();
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            return Some("unsafe_path");
        };
        parent.push(name);
        match fs::symlink_metadata(&parent) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some("missing"),
            Err(_) => return Some("unreadable"),
            Ok(meta) if crate::guard::linked(&meta) => return Some("symlink_skipped"),
            Ok(meta) if !meta.is_dir() => return Some("not_a_directory"),
            Ok(_) => {}
        }
    }
    None
}

fn entry(
    home: &Path,
    tool: &'static str,
    config_paths: Vec<(&'static str, PathBuf)>,
    dirs: Vec<(&'static str, PathBuf)>,
) -> Entry {
    let config_files: Vec<_> = config_paths
        .into_iter()
        .map(|(kind, path)| match ancestor_status(home, &path) {
            Some(status) => FileEntry {
                kind,
                path,
                status,
                bytes: None,
            },
            None => inspect_file(kind, path),
        })
        .collect();
    let asset_directories: Vec<_> = dirs
        .into_iter()
        .map(|(kind, path)| match ancestor_status(home, &path) {
            Some(status) => DirectoryEntry {
                kind,
                path,
                status,
                entries: None,
            },
            None => inspect_dir(kind, path),
        })
        .collect();
    let installed = config_files
        .iter()
        .any(|f| matches!(f.status, "present" | "symlink_skipped"))
        || asset_directories
            .iter()
            .any(|d| matches!(d.status, "present" | "symlink_skipped"));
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
            &home,
            "pi",
            vec![
                ("settings", pi.join("settings.json")),
                ("mcp_config", pi.join("mcp.json")),
            ],
            vec![("extensions", pi.join("extensions")), ("skills", pi_skills)],
        ),
        entry(
            &home,
            "codex",
            vec![("config", codex.join("config.toml"))],
            vec![("skills", codex_skills)],
        ),
        entry(
            &home,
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
                "已发现路径"
            } else {
                "未发现路径"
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
    let home = crate::storage_scan::home()?;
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
        let payload = verified_payload(&snapshot_dir, file)?;
        let actual = digest(Some(&payload));
        verified += 1;

        let target = match checked_target(&home, &file.tool, &file.kind) {
            Ok(target) => target,
            Err(_) => {
                println!(
                    "阻止  {}/{}：本机配置目录缺失或不安全",
                    file.tool, file.kind
                );
                skipped += 1;
                continue;
            }
        };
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

const CONFIG_LIMIT: u64 = 1024 * 1024;
const UNDO_LIMIT: u64 = 6 * CONFIG_LIMIT;
const UNDO_DIR: &str = ".devdisk-ai-undo";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreUndo {
    tool: String,
    kind: String,
    original: Option<Vec<u8>>,
    expected: String,
}

fn digest(bytes: Option<&[u8]>) -> String {
    bytes
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
        .unwrap_or_else(|| "absent".to_owned())
}

fn checked_target(home: &Path, tool: &str, kind: &str) -> Result<PathBuf> {
    let target = restore_target(home, tool, kind)?;
    let relative = target.strip_prefix(home)?;
    let parent = crate::guard::checked(home, relative.parent().context("missing parent")?)?;
    crate::guard::directory(&parent)?;
    Ok(target)
}

fn read_current(target: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(target) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(_) => Ok(Some(crate::guard::small_file(target, CONFIG_LIMIT)?)),
    }
}

fn verified_payload(snapshot_dir: &Path, file: &SnapshotFileView) -> Result<Vec<u8>> {
    ensure!(
        file.status == "included",
        "file was not included in snapshot"
    );
    let target = restore_target(Path::new("."), &file.tool, &file.kind)?;
    let filename = target.file_name().context("invalid target filename")?;
    let relative = safe_payload_path(&file.stored_as, &file.tool)?;
    ensure!(
        relative.file_name() == Some(filename),
        "snapshot payload filename does not match the selected configuration"
    );
    let path = crate::guard::checked(snapshot_dir, &relative)?;
    let bytes = crate::guard::small_file(&path, CONFIG_LIMIT)?;
    ensure!(
        file.bytes == Some(bytes.len() as u64)
            && file.sha256.as_deref() == Some(digest(Some(&bytes)).as_str()),
        "snapshot payload hash or size mismatch"
    );
    ensure!(
        std::str::from_utf8(&bytes).is_ok()
            && !bytes.contains(&0)
            && !contains_sensitive_marker(&bytes),
        "snapshot payload contains invalid text or sensitive markers"
    );
    Ok(bytes)
}

fn undo_directory(home: &Path, create: bool) -> Result<PathBuf> {
    let path = home.join(UNDO_DIR);
    if create {
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    fs::DirBuilder::new().mode(0o700).create(&path)?;
                }
                #[cfg(not(unix))]
                fs::create_dir(&path)?;
            }
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
    }
    crate::guard::directory(&path)
}

fn undo_path(directory: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid local undo ID"
    );
    Ok(directory.join(format!("{id}.json")))
}

fn save_undo(home: &Path, undo: &RestoreUndo) -> Result<String> {
    let directory = undo_directory(home, true)?;
    let data = serde_json::to_vec(undo)?;
    let id = digest(Some(&data));
    let path = undo_path(&directory, &id)?;
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            crate::guard::new_file(&path, &data)?;
        }
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    ensure!(
        crate::guard::small_file(&path, UNDO_LIMIT)? == data,
        "local undo verification failed"
    );
    Ok(id)
}

fn apply_restore(
    home: &Path,
    undo: RestoreUndo,
    after: Option<&[u8]>,
    confirm: bool,
) -> Result<serde_json::Value> {
    use std::io::Write;

    let target = checked_target(home, &undo.tool, &undo.kind)?;
    ensure!(undo.expected == digest(after), "invalid restore plan");
    let before = undo.original.as_deref();
    let mut report = serde_json::json!({
        "target": target,
        "before": digest(before),
        "after": undo.expected,
        "wouldChange": before != after,
        "changed": false
    });
    if !confirm || before == after {
        return Ok(report);
    }
    let unchanged = || -> Result<()> {
        ensure!(
            checked_target(home, &undo.tool, &undo.kind)? == target
                && read_current(&target)?.as_deref() == before,
            "local configuration changed; refusing to overwrite"
        );
        Ok(())
    };
    unchanged()?;
    let id = save_undo(home, &undo)?;
    eprintln!("本机回滚编号：{id}");
    if let Some(bytes) = after {
        let mut staged =
            tempfile::NamedTempFile::new_in(target.parent().context("missing parent")?)?;
        staged.write_all(bytes)?;
        staged.as_file().sync_all()?;
        unchanged()?;
        if before.is_some() {
            staged.persist(&target)?;
        } else {
            staged.persist_noclobber(&target)?;
        }
    } else {
        unchanged()?;
        fs::remove_file(&target)?;
    }
    ensure!(
        read_current(&target)?.as_deref() == after,
        "restore verification failed; local undo: {id}"
    );
    report["changed"] = serde_json::json!(true);
    report["undo"] = serde_json::json!(id);
    Ok(report)
}

/// Apply only the explicitly selected config file from a trusted snapshot.
pub fn restore_selected(
    root: &Path,
    id: &str,
    tool: &str,
    kind: &str,
    confirm: bool,
) -> Result<()> {
    let disk = crate::manifest::Disk::open(root)?;
    let _lease = disk.lock(false)?;
    let base = snapshot_base(root)?;
    let snapshot = load_snapshot(&base, id)?;
    ensure!(
        snapshot.platform == host_profile()?,
        "snapshot platform does not match this host"
    );
    let mut matches = snapshot
        .files
        .iter()
        .filter(|file| file.tool == tool && file.kind == kind);
    let file = matches
        .next()
        .context("configuration not found in snapshot")?;
    ensure!(
        matches.next().is_none(),
        "duplicate configuration in snapshot"
    );
    let snapshot_dir = crate::guard::checked(&base, Path::new(id))?;
    let payload = verified_payload(&snapshot_dir, file)?;
    let home = crate::storage_scan::home()?;
    let target = checked_target(&home, tool, kind)?;
    let undo = RestoreUndo {
        tool: tool.to_owned(),
        kind: kind.to_owned(),
        original: read_current(&target)?,
        expected: digest(Some(&payload)),
    };
    crate::output::json(&apply_restore(&home, undo, Some(&payload), confirm)?)
}

/// Offline rollback refuses to clobber edits made since the restore.
pub fn rollback_restore(id: &str, confirm: bool) -> Result<()> {
    rollback_at(&crate::storage_scan::home()?, id, confirm)
}

fn rollback_at(home: &Path, id: &str, confirm: bool) -> Result<()> {
    let directory = undo_directory(home, false)?;
    let data = crate::guard::small_file(&undo_path(&directory, id)?, UNDO_LIMIT)?;
    ensure!(digest(Some(&data)) == id, "local undo checksum mismatch");
    let undo: RestoreUndo = serde_json::from_slice(&data)?;
    ensure!(
        undo.original
            .as_ref()
            .is_none_or(|bytes| bytes.len() as u64 <= CONFIG_LIMIT),
        "oversized local undo payload"
    );
    let target = checked_target(home, &undo.tool, &undo.kind)?;
    let current = read_current(&target)?;
    ensure!(
        digest(current.as_deref()) == undo.expected,
        "local configuration changed since restore; refusing rollback"
    );
    let redo = RestoreUndo {
        tool: undo.tool,
        kind: undo.kind,
        original: current,
        expected: digest(undo.original.as_deref()),
    };
    crate::output::json(&apply_restore(
        home,
        redo,
        undo.original.as_deref(),
        confirm,
    )?)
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
    fn snapshot_payload_requires_matching_file_and_digest() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("files/codex")).unwrap();
        let path = root.join("files/codex/config.toml");
        let payload = b"model = \"example\"";
        fs::write(&path, payload).unwrap();
        let mut file = SnapshotFileView {
            tool: "codex".into(),
            kind: "config".into(),
            stored_as: "files/codex/config.toml".into(),
            status: "included".into(),
            bytes: Some(payload.len() as u64),
            sha256: Some(digest(Some(payload))),
        };
        assert_eq!(verified_payload(root, &file).unwrap(), payload);
        fs::write(&path, b"tampered").unwrap();
        assert!(verified_payload(root, &file).is_err());
        let sensitive = b"api_key = \"secret\"";
        fs::write(&path, sensitive).unwrap();
        file.bytes = Some(sensitive.len() as u64);
        file.sha256 = Some(digest(Some(sensitive)));
        assert!(verified_payload(root, &file).is_err());
        file.stored_as = "files/codex/wrong.toml".into();
        assert!(verified_payload(root, &file).is_err());
    }

    #[test]
    fn restore_and_rollback_preserve_local_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        fs::create_dir(home.join(".codex")).unwrap();
        let path = home.join(".codex/config.toml");
        fs::write(&path, b"before").unwrap();
        let plan = || RestoreUndo {
            tool: "codex".into(),
            kind: "config".into(),
            original: Some(b"before".to_vec()),
            expected: digest(Some(b"after")),
        };
        let preview = apply_restore(home, plan(), Some(b"after"), false).unwrap();
        assert_eq!(preview["changed"], false);
        assert!(!home.join(UNDO_DIR).exists());
        assert_eq!(fs::read(&path).unwrap(), b"before");
        let report = apply_restore(home, plan(), Some(b"after"), true).unwrap();
        let id = report["undo"].as_str().unwrap();
        fs::write(&path, b"new edits").unwrap();
        assert!(rollback_at(home, id, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"new edits");
        fs::write(&path, b"after").unwrap();
        rollback_at(home, id, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"after");
        rollback_at(home, id, true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"before");
    }

    #[test]
    fn rollback_removes_only_a_newly_created_config() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        fs::create_dir(home.join(".codex")).unwrap();
        let undo = RestoreUndo {
            tool: "codex".into(),
            kind: "config".into(),
            original: None,
            expected: digest(Some(b"new")),
        };
        let report = apply_restore(home, undo, Some(b"new"), true).unwrap();
        let path = home.join(".codex/config.toml");
        assert_eq!(fs::read(&path).unwrap(), b"new");
        rollback_at(home, report["undo"].as_str().unwrap(), true).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn restore_blocks_linked_config_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), tmp.path().join(".codex")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(outside.path(), tmp.path().join(".codex")).unwrap();
        assert!(checked_target(tmp.path(), "codex", "config").is_err());
    }

    #[test]
    fn inventory_skips_linked_ancestors() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("config.toml"), b"private").unwrap();
        fs::create_dir(outside.path().join("skills")).unwrap();
        let linked = tmp.path().join(".codex");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), &linked).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(outside.path(), &linked).unwrap();
        let report = entry(
            tmp.path(),
            "codex",
            vec![("config", linked.join("config.toml"))],
            vec![("skills", linked.join("skills"))],
        );
        assert!(report.installed);
        assert_eq!(report.config_files[0].status, "symlink_skipped");
        assert!(report.config_files[0].bytes.is_none());
        assert_eq!(report.asset_directories[0].status, "symlink_skipped");
        assert!(report.asset_directories[0].entries.is_none());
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
