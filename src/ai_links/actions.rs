//! Explicit, single-tool AI home transfers. Original data is never removed.
use super::{candidates, matches_candidate, profile, RootInfo, TOOLS};
use crate::{guard, manifest, output, storage_scan};
use anyhow::{bail, ensure, Context, Result};
use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

const PENDING: &str = ".devdisk-ai-home-pending";

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Tool {
    Codex,
    Pi,
    ClaudeCode,
}

impl Tool {
    pub(super) fn names(self) -> (&'static str, &'static str, &'static str) {
        TOOLS[match self {
            Self::Codex => 0,
            Self::Pi => 1,
            Self::ClaudeCode => 2,
        }]
    }
}

#[derive(Subcommand)]
pub enum Action {
    /// Preview or copy one local AI home to its platform-specific DevDisk directory
    Migrate {
        root: PathBuf,
        tool: Tool,
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Recreate a missing local link to an already prepared AI home (no overwrite)
    Attach {
        root: PathBuf,
        tool: Tool,
        #[arg(long)]
        legacy: bool,
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Copy the current SSD AI home back to this computer and preserve the old link
    Return {
        root: PathBuf,
        tool: Tool,
        #[arg(long)]
        confirm: Option<String>,
    },
    /// List local candidates for offline recovery without reading private data
    RecoveryList { tool: Tool },
    /// Restore a selected historical local copy without requiring an SSD
    Recover {
        tool: Tool,
        backup: String,
        #[arg(long)]
        confirm: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Tree {
    pub(super) files: u64,
    pub(super) directories: u64,
    pub(super) bytes: u64,
    pub(super) sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    operation: &'static str,
    tool: &'static str,
    disk_id: String,
    local: PathBuf,
    source: PathBuf,
    destination: PathBuf,
    prior_link: Option<PathBuf>,
    reuse_verified_copy: bool,
    tree: Tree,
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn confirmation(plan: &Plan) -> Result<String> {
    Ok(hash(&serde_json::to_vec(plan)?))
}

pub(super) fn private_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir(path)?;
    Ok(())
}

pub(super) fn directory_child(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => private_directory(&path)?,
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    guard::directory(&path)
}

fn relative_name(root: &Path, path: &Path) -> Result<String> {
    let relative = path.strip_prefix(root)?;
    let name = relative.to_str().context("non-UTF8 AI home path")?;
    ensure!(
        !relative.components().any(|part| {
            part.as_os_str()
                .to_str()
                .is_none_or(|name| name.eq_ignore_ascii_case(PENDING) || name.contains(['\\', ':']))
        }),
        "unsupported AI home filename"
    );
    Ok(name.replace('\\', "/"))
}

// No arbitrary link traversal, special files, or printing of file contents.
pub(super) fn tree(root: &Path, allow_pending: bool) -> Result<Tree> {
    guard::directory(root)?;
    let mut digest = Sha256::new();
    let (mut files, mut directories, mut bytes) = (0u64, 0u64, 0u64);
    for item in WalkDir::new(root)
        .follow_root_links(false)
        .min_depth(1)
        .sort_by_file_name()
    {
        let entry = item?;
        let rel = entry.path().strip_prefix(root)?;
        if allow_pending && rel == Path::new(PENDING) {
            continue;
        }
        let name = relative_name(root, entry.path())?;
        let path = guard::checked(root, rel)?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(meta.is_dir() || meta.is_file(), "special AI home entry");
        digest.update((name.len() as u64).to_le_bytes());
        digest.update(name.as_bytes());
        digest.update([u8::from(meta.is_file())]);
        if meta.is_dir() {
            directories += 1;
        } else {
            files += 1;
            digest.update(meta.len().to_le_bytes());
            let copied = io::copy(&mut fs::File::open(&path)?, &mut digest)?;
            ensure!(copied == meta.len(), "AI home file changed while reading");
            bytes = bytes.checked_add(copied).context("size overflow")?;
        }
    }
    Ok(Tree {
        files,
        directories,
        bytes,
        sha256: format!("{:x}", digest.finalize()),
    })
}

pub(super) fn require_space(parent: &Path, tree: &Tree) -> Result<()> {
    let required = tree
        .bytes
        .saturating_add((tree.files + tree.directories + 2).saturating_mul(4096))
        .saturating_add(8 << 20);
    ensure!(
        fs2::available_space(parent)? >= required,
        "insufficient free space for a full verified private copy"
    );
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.write(true).create_new(true).open(to)?;
    let mut input = fs::File::open(from)?;
    let meta = input.metadata()?;
    ensure!(
        io::copy(&mut input, &mut output)? == meta.len(),
        "AI home file changed during copy"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Private by default, retain the owner executable bit if present.
        output.set_permissions(fs::Permissions::from_mode(
            0o600 | (meta.permissions().mode() & 0o100),
        ))?;
    }
    output.sync_all()?;
    Ok(())
}

pub(super) fn copy_verified(source: &Path, target: &Path, expected: &Tree) -> Result<()> {
    ensure!(
        !target.starts_with(source) && !source.starts_with(target),
        "nested AI home transfer"
    );
    guard::directory(source)?;
    let parent = guard::directory(target.parent().context("missing parent")?)?;
    require_space(&parent, expected)?;
    // Exclusive creation; partial copies are never reused or deleted automatically.
    private_directory(target)?;
    guard::new_file(&target.join(PENDING), b"INCOMPLETE\n")?;
    for item in WalkDir::new(source)
        .follow_root_links(false)
        .min_depth(1)
        .sort_by_file_name()
    {
        let entry = item?;
        relative_name(source, entry.path())?;
        let rel = entry.path().strip_prefix(source)?;
        let from = guard::checked(source, rel)?;
        let meta = fs::symlink_metadata(&from)?;
        let parent = guard::checked(target, rel.parent().context("missing parent")?)?;
        let dest = parent.join(entry.file_name());
        if meta.is_dir() {
            private_directory(&dest)?;
        } else {
            ensure!(meta.is_file(), "special AI home entry");
            copy_file(&from, &dest)?;
        }
    }
    ensure!(
        tree(source, false)? == *expected && tree(target, true)? == *expected,
        "AI home changed or copy verification failed; source and partial copy retained"
    );
    ensure!(
        guard::small_file(&target.join(PENDING), 32)? == b"INCOMPLETE\n",
        "unexpected pending marker"
    );
    fs::remove_file(target.join(PENDING))?;
    Ok(())
}

fn create_link(target: &Path, local: &Path) -> Result<()> {
    guard::absent(local)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, local)?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(crate::session::exported(target), local)?;
    let actual = fs::read_link(local)?;
    ensure!(
        super::same_absolute_path(&actual, target) && same_file::is_same_file(local, target)?,
        "created link differs from planned target"
    );
    Ok(())
}

fn current_link(local: &Path) -> Result<PathBuf> {
    ensure!(
        guard::linked(&fs::symlink_metadata(local)?),
        "local entry is not a link"
    );
    Ok(fs::read_link(local)?)
}

fn reserve(home: &Path, name: &str, purpose: &str, plan: &Plan) -> Result<PathBuf> {
    let path = home.join(format!("{name}.{purpose}-devdisk-{}", manifest::nonce()));
    private_directory(&path)?;
    guard::new_file(&path.join("plan.json"), &serde_json::to_vec_pretty(plan)?)?;
    eprintln!("保留恢复目录：{}", path.display());
    Ok(path)
}

fn show(plan: &Plan, confirm: Option<&str>) -> Result<bool> {
    let token = confirmation(plan)?;
    if let Some(provided) = confirm {
        ensure!(
            provided == token,
            "plan changed; run the preview again and review the new confirmation"
        );
    }
    output::json(&serde_json::json!({
        "plan": plan,
        "confirmation": token,
        "preview": confirm.is_none(),
        "warning": "Full AI homes may contain credentials and sessions. Use a trusted private disk, stop the tool, retain all originals. No runtime validation is performed."
    }))?;
    Ok(confirm.is_some())
}

pub(super) fn lock_local(home: &Path) -> Result<fs::File> {
    let path = home.join(".devdisk-ai-home.lock");
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match fs::symlink_metadata(&path) {
        Ok(meta) => ensure!(
            !guard::linked(&meta) && meta.is_file(),
            "unsafe local AI home lock"
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let file = options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    fs2::FileExt::try_lock_exclusive(&file).context("another local AI home operation is active")?;
    Ok(file)
}

fn migrated_target(disk: &manifest::Disk, profile: &str, folder: &str) -> Result<PathBuf> {
    Ok(disk.profile(profile)?.join("AI").join(folder).join("Home"))
}

pub(super) fn inspect_target(root: &Path, target: &Path) -> Result<Option<PathBuf>> {
    let relative = target.strip_prefix(root)?;
    let mut path = root.to_owned();
    for component in relative.components() {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
            Ok(meta) => ensure!(
                !guard::linked(&meta) && meta.is_dir(),
                "unsafe target directory chain"
            ),
        }
    }
    Ok(Some(path))
}

fn migrate(
    home: &Path,
    disk: &manifest::Disk,
    profile: &str,
    tool: Tool,
    confirm: Option<&str>,
) -> Result<()> {
    let (tool_name, local_name, folder) = tool.names();
    let local = home.join(local_name);
    let source = guard::directory(&local)?;
    let target = migrated_target(disk, profile, folder)?;
    ensure!(
        !target.starts_with(&source) && !source.starts_with(&target),
        "nested AI home transfer"
    );
    let expected = tree(&source, false)?;
    let existing = inspect_target(&disk.root, &target)?;
    let reuse = existing.is_some();
    if let Some(path) = existing {
        ensure!(
            tree(&path, false)? == expected,
            "SSD target already exists but differs; nothing overwritten"
        );
    } else {
        require_space(&disk.root, &expected)?;
    }
    let plan = Plan {
        operation: "migrate",
        tool: tool_name,
        disk_id: disk.marker.disk_id.clone(),
        local: local.clone(),
        source: source.clone(),
        destination: target.clone(),
        prior_link: None,
        reuse_verified_copy: reuse,
        tree: expected,
    };
    if !show(&plan, confirm)? {
        return Ok(());
    }
    let _local_lock = lock_local(home)?;
    if !reuse {
        let platform = disk.profile(profile)?;
        let ai = directory_child(&platform, "AI")?;
        let parent = directory_child(&ai, folder)?;
        ensure!(parent.join("Home") == target, "target path changed");
        copy_verified(&source, &target, &plan.tree)?;
    }
    ensure!(
        inspect_target(&disk.root, &target)?.is_some()
            && tree(&source, false)? == plan.tree
            && tree(&target, false)? == plan.tree,
        "source or target changed; local entry has not been switched"
    );
    let backup = reserve(home, local_name, "backup", &plan)?;
    let original = backup.join("Home");
    guard::directory(&local)?;
    guard::absent(&original)?;
    fs::rename(&local, &original)?;
    if let Err(error) = create_link(&target, &local) {
        // Never overwrite a path created by a concurrent process.
        if guard::absent(&local).is_ok() {
            let _ = fs::rename(&original, &local);
        }
        bail!(
            "link failed: {error:#}; inspect original at {}",
            original.display()
        );
    }
    output::json(&serde_json::json!({
        "status": "linked",
        "originalRetained": original,
        "destination": target
    }))
}

fn attach(
    home: &Path,
    disk: &manifest::Disk,
    profile: &str,
    tool: Tool,
    legacy: bool,
    confirm: Option<&str>,
) -> Result<()> {
    let (tool_name, local_name, folder) = tool.names();
    let local = home.join(local_name);
    guard::absent(&local)?;
    ensure!(
        !legacy || profile.starts_with("mac-"),
        "legacy layout is Mac-only"
    );
    let target = if legacy {
        disk.root.join("AI").join(folder).join("Home")
    } else {
        migrated_target(disk, profile, folder)?
    };
    let target = inspect_target(&disk.root, &target)?.context("missing prepared AI home")?;
    let expected = tree(&target, false)?;
    ensure!(expected.files > 0, "prepared AI home is empty");
    let plan = Plan {
        operation: "attach",
        tool: tool_name,
        disk_id: disk.marker.disk_id.clone(),
        local: local.clone(),
        source: target.clone(),
        destination: local.clone(),
        prior_link: None,
        reuse_verified_copy: false,
        tree: expected,
    };
    if !show(&plan, confirm)? {
        return Ok(());
    }
    let _local_lock = lock_local(home)?;
    ensure!(
        inspect_target(&disk.root, &target)?.is_some() && tree(&target, false)? == plan.tree,
        "prepared AI home changed"
    );
    create_link(&target, &local)?;
    output::json(&serde_json::json!({
        "status": "attached",
        "local": local,
        "target": target
    }))
}

fn return_home(
    home: &Path,
    disk: &manifest::Disk,
    supplied_root: &Path,
    profile: &str,
    tool: Tool,
    confirm: Option<&str>,
) -> Result<()> {
    let (tool_name, local_name, folder) = tool.names();
    let local = home.join(local_name);
    let prior = current_link(&local)?;
    // Reuse the already validated disk and lease instead of reopening its
    // marker (Windows may deny reads through a second handle while locked).
    let root = RootInfo {
        path: supplied_root.to_owned(),
        canonical: Some(disk.root.clone()),
        status: "registered",
        disk_id: Some(disk.marker.disk_id.clone()),
    };
    let candidate = candidates(&root, profile, folder)?
        .into_iter()
        .find(|candidate| matches_candidate(&root, candidate, &prior))
        .context("local link does not point to an expected AI home")?;
    let relative = candidate.path.strip_prefix(supplied_root)?;
    let source = inspect_target(&disk.root, &disk.root.join(relative))?
        .context("AI home on SSD is missing")?;
    ensure!(
        !home.starts_with(&source),
        "local home is inside SSD source"
    );
    let expected = tree(&source, false)?;
    require_space(home, &expected)?;
    let plan = Plan {
        operation: "return",
        tool: tool_name,
        disk_id: disk.marker.disk_id.clone(),
        local: local.clone(),
        source: source.clone(),
        destination: local.clone(),
        prior_link: Some(prior.clone()),
        reuse_verified_copy: false,
        tree: expected,
    };
    if !show(&plan, confirm)? {
        return Ok(());
    }
    let _local_lock = lock_local(home)?;
    let recovery = reserve(home, local_name, "return", &plan)?;
    let staged = recovery.join("Home");
    copy_verified(&source, &staged, &plan.tree)?;
    ensure!(
        current_link(&local)? == prior
            && inspect_target(&disk.root, &source)?.is_some()
            && tree(&source, false)? == plan.tree,
        "local link or SSD data changed; no switch performed"
    );
    let previous = recovery.join("PreviousLink");
    guard::absent(&previous)?;
    fs::rename(&local, &previous)?;
    let switched = (|| -> Result<()> {
        guard::absent(&local)?;
        fs::rename(&staged, &local)?;
        Ok(())
    })();
    if let Err(error) = switched {
        if guard::absent(&local).is_ok() {
            let _ = fs::rename(&previous, &local);
        }
        bail!(
            "return switch failed: {error:#}; inspect {}",
            recovery.display()
        );
    }
    ensure!(
        tree(&local, false)? == plan.tree,
        "local copy verification failed; SSD data and archived link retained"
    );
    output::json(&serde_json::json!({
        "status": "returned",
        "ssdRetained": source,
        "previousLink": previous,
        "local": local
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryCandidate {
    name: String,
    path: PathBuf,
    kind: &'static str,
    status: &'static str,
}

#[derive(Deserialize)]
struct RecoveryRecord {
    operation: String,
    tool: String,
    local: PathBuf,
    tree: Tree,
}

fn recovery_kind(local: &str, name: &str) -> Result<&'static str> {
    ensure!(
        name.len() <= 200
            && !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.+".contains(&byte)),
        "invalid backup name"
    );
    for (suffix, kind) in [
        (".backup-devdisk-", "managed_backup"),
        (".return-devdisk-", "interrupted_return"),
        (".recover-devdisk-", "interrupted_recovery"),
        (".backup-", "legacy_backup"),
    ] {
        let prefix = format!("{local}{suffix}");
        if name.starts_with(&prefix) && name.len() > prefix.len() {
            return Ok(kind);
        }
    }
    bail!("backup name does not belong to selected tool")
}

fn local_recovery_list(home: &Path, tool: Tool) -> Result<Vec<RecoveryCandidate>> {
    let (_, local_name, _) = tool.names();
    let mut items = Vec::new();
    for entry in fs::read_dir(home)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Ok(kind) = recovery_kind(local_name, name) else {
            continue;
        };
        let path = entry.path();
        let status = match fs::symlink_metadata(&path) {
            Ok(meta) if guard::linked(&meta) => "blocked_link",
            Ok(meta) if !meta.is_dir() => "not_directory",
            Ok(_) if kind == "legacy_backup" => "unverified_candidate",
            Ok(_) => match fs::symlink_metadata(path.join("Home")) {
                Ok(meta) if guard::linked(&meta) || !meta.is_dir() => "blocked_payload",
                Ok(_) => "candidate_needs_verification",
                Err(error) if error.kind() == io::ErrorKind::NotFound => "no_payload",
                Err(_) => "unreadable",
            },
            Err(_) => "unreadable",
        };
        items.push(RecoveryCandidate {
            name: name.to_owned(),
            path,
            kind,
            status,
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

fn recovery_source(home: &Path, tool: Tool, name: &str) -> Result<(PathBuf, bool, Tree)> {
    let (tool_name, local_name, _) = tool.names();
    let kind = recovery_kind(local_name, name)?;
    let dir = guard::checked(home, Path::new(name))?;
    let dir = guard::directory(&dir)?;
    if kind == "legacy_backup" {
        let expected = tree(&dir, false)?;
        return Ok((dir, false, expected));
    }
    // Recorded paths are never used as source or destination paths.
    let record: RecoveryRecord =
        serde_json::from_slice(&guard::small_file(&dir.join("plan.json"), 64 * 1024)?)?;
    ensure!(
        record.tool == tool_name
            && super::same_absolute_path(&record.local, &home.join(local_name))
            && match kind {
                "managed_backup" => record.operation == "migrate",
                "interrupted_return" => record.operation == "return",
                _ => matches!(
                    record.operation.as_str(),
                    "recover_verified" | "recover_legacy"
                ),
            },
        "recovery record does not match the selected home"
    );
    let source = guard::checked(&dir, Path::new("Home"))?;
    let source = guard::directory(&source)?;
    let expected = tree(&source, false)?;
    ensure!(
        expected == record.tree,
        "recovery copy does not match its recorded digest"
    );
    Ok((source, true, expected))
}

fn recoverable_link(local: &Path, folder: &str) -> Result<Option<PathBuf>> {
    match fs::symlink_metadata(local) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(meta) => {
            ensure!(
                guard::linked(&meta),
                "local home exists; never overwrite a normal directory or file"
            );
            let prior = fs::read_link(local)?;
            ensure!(
                prior.is_absolute()
                    && prior.ends_with(Path::new("AI").join(folder).join("Home"))
                    && !prior
                        .components()
                        .any(|part| matches!(part, std::path::Component::ParentDir)),
                "existing link is not a recognized AI home; inspect it manually"
            );
            Ok(Some(prior))
        }
    }
}

fn recover(home: &Path, tool: Tool, backup: &str, confirm: Option<&str>) -> Result<()> {
    let (tool_name, local_name, folder) = tool.names();
    let local = home.join(local_name);
    let prior = recoverable_link(&local, folder)?;
    let (source, recorded, expected) = recovery_source(home, tool, backup)?;
    require_space(home, &expected)?;
    let plan = Plan {
        operation: if recorded {
            "recover_verified"
        } else {
            "recover_legacy"
        },
        tool: tool_name,
        disk_id: "offline".to_owned(),
        local: local.clone(),
        source: source.clone(),
        destination: local.clone(),
        prior_link: prior.clone(),
        reuse_verified_copy: false,
        tree: expected,
    };
    eprintln!("历史副本恢复：可能缺少迁移后新增的会话和配置；不会删除 SSD 数据。");
    if !show(&plan, confirm)? {
        return Ok(());
    }
    let _local_lock = lock_local(home)?;
    let recovery = reserve(home, local_name, "recover", &plan)?;
    let staged = recovery.join("Home");
    copy_verified(&source, &staged, &plan.tree)?;
    ensure!(
        recoverable_link(&local, folder)? == prior && tree(&source, false)? == plan.tree,
        "local entry or backup changed; no switch performed"
    );
    let previous = recovery.join("PreviousLink");
    if prior.is_some() {
        guard::absent(&previous)?;
        fs::rename(&local, &previous)?;
    }
    let switched = (|| -> Result<()> {
        guard::absent(&local)?;
        fs::rename(&staged, &local)?;
        Ok(())
    })();
    if let Err(error) = switched {
        if prior.is_some() && guard::absent(&local).is_ok() {
            let _ = fs::rename(&previous, &local);
        }
        bail!(
            "offline switch failed: {error:#}; inspect {}",
            recovery.display()
        );
    }
    ensure!(
        tree(&local, false)? == plan.tree,
        "recovered local copy failed verification; backup retained"
    );
    output::json(&serde_json::json!({
        "status": "recovered_historical_copy",
        "backupRetained": source,
        "previousLink": prior.as_ref().map(|_| previous),
        "local": local,
        "warning": "This is a historical copy, not necessarily the latest SSD data"
    }))
}

pub fn run(action: Action) -> Result<()> {
    let home = storage_scan::home()?;
    match &action {
        Action::RecoveryList { tool } => {
            return output::json(&local_recovery_list(&home, *tool)?);
        }
        Action::Recover {
            tool,
            backup,
            confirm,
        } => return recover(&home, *tool, backup, confirm.as_deref()),
        _ => {}
    }
    let profile = profile(None)?;
    let (root, confirm) = match &action {
        Action::Migrate { root, confirm, .. }
        | Action::Attach { root, confirm, .. }
        | Action::Return { root, confirm, .. } => (root, confirm),
        _ => unreachable!("offline actions were handled above"),
    };
    ensure!(
        root.is_absolute()
            && !root
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir)),
        "DevDisk root must be an absolute path without parent traversal"
    );
    let disk = manifest::Disk::open(root)?;
    disk.profile(profile)?;
    let _lease = disk.lock(confirm.is_some())?;
    match action {
        Action::Migrate { tool, confirm, .. } => {
            migrate(&home, &disk, profile, tool, confirm.as_deref())
        }
        Action::Attach {
            tool,
            legacy,
            confirm,
            ..
        } => attach(&home, &disk, profile, tool, legacy, confirm.as_deref()),
        Action::Return {
            root,
            tool,
            confirm,
        } => return_home(&home, &disk, &root, profile, tool, confirm.as_deref()),
        _ => unreachable!("offline actions were handled above"),
    }
}

pub fn menu() -> Result<()> {
    use crate::menu::{ask, select, yes};
    println!(
        "1 迁到 SSD（保留原件）  2 连接已有 SSD 数据（仅本机入口缺失）  3 迁回本机（保留 SSD）"
    );
    println!("4 查看本机恢复候选  5 离线恢复历史备份（保留原件）");
    let operation = select(5)?;
    println!("1 Codex  2 Pi  3 Claude Code");
    let tool = [Tool::Codex, Tool::Pi, Tool::ClaudeCode][select(3)?];
    if operation == 3 {
        return run(Action::RecoveryList { tool });
    }
    if operation == 4 {
        run(Action::RecoveryList { tool })?;
        let backup = ask("输入候选目录的完整 name（非路径）")?;
        let action = |confirm| Action::Recover {
            tool,
            backup: backup.clone(),
            confirm,
        };
        run(action(None))?;
        if yes("已停止 AI 工具，接受历史数据可能落后于 SSD？[y/N]")? {
            let token = ask("输入 confirmation（回车取消）")?;
            if !token.is_empty() {
                run(action(Some(token)))?;
            }
        }
        return Ok(());
    }
    let root = PathBuf::from(ask("输入已登记的 DevDisk 绝对根目录")?);
    let legacy = operation == 1 && yes("使用旧 Mac AI/工具/Home 目录？[y/N]")?;
    let action = |confirm| match operation {
        0 => Action::Migrate {
            root: root.clone(),
            tool,
            confirm,
        },
        1 => Action::Attach {
            root: root.clone(),
            tool,
            legacy,
            confirm,
        },
        _ => Action::Return {
            root: root.clone(),
            tool,
            confirm,
        },
    };
    run(action(None))?;
    if yes("已退出工具、确认磁盘可信且了解完整数据可能包含密钥？[y/N]")? {
        let token = ask("输入预览结果中的 confirmation（回车取消）")?;
        if !token.is_empty() {
            run(action(Some(token)))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_private_copy_keeps_source_and_rejects_existing_target() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        let target = tmp.path().join("target");
        fs::create_dir(&source).unwrap();
        fs::create_dir(source.join("sessions")).unwrap();
        fs::write(source.join("auth.json"), b"fake-test-value").unwrap();
        fs::write(source.join("sessions/log"), b"log").unwrap();
        let expected = tree(&source, false).unwrap();
        copy_verified(&source, &target, &expected).unwrap();
        assert_eq!(tree(&target, false).unwrap(), expected);
        assert!(source.join("auth.json").is_file());
        assert!(!target.join(PENDING).exists());
        assert!(copy_verified(&source, &target, &expected).is_err());
        assert_eq!(
            fs::read(target.join("auth.json")).unwrap(),
            b"fake-test-value"
        );
    }

    #[test]
    fn pending_or_linked_data_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join(PENDING), b"INCOMPLETE\n").unwrap();
        assert!(tree(&source, false).is_err());
        fs::remove_file(source.join(PENDING)).unwrap();
        let other = tmp.path().join("other");
        fs::create_dir(&other).unwrap();
        create_link(&other, &source.join("linked")).unwrap();
        assert!(tree(&source, false).is_err());
    }

    #[test]
    fn source_changes_stop_copy_switch() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        let target = tmp.path().join("target");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("config"), b"before").unwrap();
        let expected = tree(&source, false).unwrap();
        fs::write(source.join("config"), b"after").unwrap();
        assert!(copy_verified(&source, &target, &expected).is_err());
        assert!(target.join(PENDING).exists());
        assert_eq!(fs::read(source.join("config")).unwrap(), b"after");
    }

    #[test]
    fn migrate_and_return_keep_both_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let home = guard::directory(tmp.path()).unwrap().join("home");
        let root = home.parent().unwrap().join("disk");
        fs::create_dir(&home).unwrap();
        let disk = manifest::Disk::init(&root, manifest::Role::Simulation).unwrap();
        let local = home.join(".codex");
        fs::create_dir(&local).unwrap();
        fs::write(local.join("config.toml"), b"before").unwrap();
        let profile = "mac-arm64";
        let target = migrated_target(&disk, profile, "Codex").unwrap();
        let source = guard::directory(&local).unwrap();
        let plan = Plan {
            operation: "migrate",
            tool: "codex",
            disk_id: disk.marker.disk_id.clone(),
            local: local.clone(),
            source: source.clone(),
            destination: target.clone(),
            prior_link: None,
            reuse_verified_copy: false,
            tree: tree(&source, false).unwrap(),
        };
        migrate(&home, &disk, profile, Tool::Codex, None).unwrap();
        assert!(!target.exists());
        assert!(migrate(&home, &disk, profile, Tool::Codex, Some("wrong")).is_err());
        assert!(!target.exists());
        migrate(
            &home,
            &disk,
            profile,
            Tool::Codex,
            Some(&confirmation(&plan).unwrap()),
        )
        .unwrap();
        assert_eq!(fs::read(target.join("config.toml")).unwrap(), b"before");
        let old_link = current_link(&local).unwrap();
        assert!(fs::read_dir(&home).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".codex.backup-devdisk-")
                && entry.path().join("Home/config.toml").is_file()
        }));
        fs::write(target.join("config.toml"), b"after").unwrap();
        let plan = Plan {
            operation: "return",
            tool: "codex",
            disk_id: disk.marker.disk_id.clone(),
            local: local.clone(),
            source: target.clone(),
            destination: local.clone(),
            prior_link: Some(old_link),
            reuse_verified_copy: false,
            tree: tree(&target, false).unwrap(),
        };
        return_home(
            &home,
            &disk,
            &root,
            profile,
            Tool::Codex,
            Some(&confirmation(&plan).unwrap()),
        )
        .unwrap();
        assert_eq!(fs::read(local.join("config.toml")).unwrap(), b"after");
        assert_eq!(fs::read(target.join("config.toml")).unwrap(), b"after");
        assert!(!guard::linked(&fs::symlink_metadata(&local).unwrap()));
    }

    #[test]
    fn offline_legacy_recovery_keeps_copy_and_disconnected_link() {
        let tmp = tempfile::tempdir().unwrap();
        let home = guard::directory(tmp.path()).unwrap();
        let backup = ".codex.backup-20261226";
        let source = home.join(backup);
        let local = home.join(".codex");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("config.toml"), b"historical").unwrap();
        let disk = home.join("disconnected/AI/Codex/Home");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&disk, &local).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(crate::session::exported(&disk), &local).unwrap();
        let prior = recoverable_link(&local, "Codex").unwrap();
        let plan = Plan {
            operation: "recover_legacy",
            tool: "codex",
            disk_id: "offline".to_owned(),
            local: local.clone(),
            source: source.clone(),
            destination: local.clone(),
            prior_link: prior,
            reuse_verified_copy: false,
            tree: tree(&source, false).unwrap(),
        };
        assert_eq!(local_recovery_list(&home, Tool::Codex).unwrap().len(), 1);
        recover(&home, Tool::Codex, backup, None).unwrap();
        assert!(recoverable_link(&local, "Codex").unwrap().is_some());
        recover(
            &home,
            Tool::Codex,
            backup,
            Some(&confirmation(&plan).unwrap()),
        )
        .unwrap();
        assert_eq!(fs::read(local.join("config.toml")).unwrap(), b"historical");
        assert_eq!(fs::read(source.join("config.toml")).unwrap(), b"historical");
        assert!(recover(&home, Tool::Codex, backup, None).is_err());
    }

    #[test]
    fn managed_recovery_checks_digest_and_refuses_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let home = guard::directory(tmp.path()).unwrap();
        let local = home.join(".codex");
        let backup = ".codex.backup-devdisk-test";
        let dir = home.join(backup);
        let source = dir.join("Home");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("config"), b"before").unwrap();
        let plan = Plan {
            operation: "migrate",
            tool: "codex",
            disk_id: "fake-test-id".to_owned(),
            local: local.clone(),
            source: local,
            destination: home.join("disk"),
            prior_link: None,
            reuse_verified_copy: false,
            tree: tree(&source, false).unwrap(),
        };
        fs::write(dir.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
        assert!(recovery_source(&home, Tool::Codex, backup).unwrap().1);
        fs::write(source.join("config"), b"changed").unwrap();
        assert!(recovery_source(&home, Tool::Codex, backup).is_err());
        assert!(recovery_source(&home, Tool::Codex, "../bad").is_err());
        assert!(recovery_source(&home, Tool::Pi, backup).is_err());
    }

    #[test]
    fn attach_never_overwrites_local_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        let local = tmp.path().join("local");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&local).unwrap();
        assert!(create_link(&source, &local).is_err());
        assert!(local.is_dir());
        assert!(!guard::linked(&fs::symlink_metadata(&local).unwrap()));
    }
}
