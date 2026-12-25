//! SDK copies may contain *internal* relative links. Ordinary data backups
//! continue to reject links. Never invoke an SDK while copying or verifying.
use super::{launcher, version_dir, version_parent, Tool, ACTIVE};
use crate::{guard, manifest::MARKER, migration, output};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};
use walkdir::WalkDir;

const RECEIPT: &str = ".devdisk-sdk.json";

#[derive(Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
struct Snapshot {
    files: u64,
    directories: u64,
    links: u64,
    bytes: u64,
    sha256: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema: u8,
    profile: String,
    tool: Tool,
    version: String,
    contents: Snapshot,
}

fn relative_link(root: &Path, rel: &Path) -> Result<PathBuf> {
    ensure!(cfg!(unix), "Windows reparse points are unsupported");
    let path = root.join(rel);
    let target = fs::read_link(&path)?;
    let mut depth = rel.components().count() - 1;
    for part in target.components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::CurDir => (),
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => anyhow::bail!("external or absolute SDK link: {}", rel.display()),
        }
    }
    ensure!(
        path.canonicalize()?.starts_with(root),
        "link escapes the SDK"
    );
    Ok(target)
}

fn permitted(name: &str) -> bool {
    !migration::private(name)
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && ![
            MARKER,
            ACTIVE,
            RECEIPT,
            ".devdisk-partial",
            ".devdisk-receipt.json",
        ]
        .iter()
        .any(|item| name.eq_ignore_ascii_case(item))
}

fn update_path(hash: &mut Sha256, path: &Path) -> Result<()> {
    let name = path
        .to_str()
        .context("non-UTF8 SDK path")?
        .replace('\\', "/");
    hash.update((name.len() as u64).to_le_bytes());
    hash.update(name.as_bytes());
    Ok(())
}

// Stable ordered traversal is shared by the dry run, staging and verification.
fn snapshot(
    root: &Path,
    stage: Option<&Path>,
    hash_files: bool,
    installed: bool,
) -> Result<Snapshot> {
    let root = guard::directory(root)?;
    let mut sum = Snapshot::default();
    let mut hash = Sha256::new();
    for item in WalkDir::new(&root)
        .follow_root_links(false)
        .min_depth(1)
        .sort_by_file_name()
    {
        let entry = item?;
        let rel = entry.path().strip_prefix(&root)?;
        if installed && rel == Path::new(RECEIPT) {
            continue;
        }
        let name = entry.file_name().to_str().context("non-UTF8 SDK entry")?;
        ensure!(permitted(name), "protected SDK entry: {}", rel.display());
        let parent = rel.parent().context("missing parent")?;
        let from = guard::checked(&root, parent)?.join(name);
        let meta = fs::symlink_metadata(&from)?;
        let to = stage
            .map(|dir| guard::checked(dir, parent).map(|p| p.join(name)))
            .transpose()?;
        update_path(&mut hash, rel)?;
        if guard::linked(&meta) {
            let link = relative_link(&root, rel)?;
            hash.update([2]);
            update_path(&mut hash, &link)?;
            sum.links += 1;
            #[cfg(unix)]
            if let Some(to) = to {
                std::os::unix::fs::symlink(&link, to)?;
            }
        } else if meta.is_dir() {
            hash.update([1]);
            sum.directories += 1;
            if let Some(to) = to {
                fs::create_dir(to)?;
            }
        } else {
            ensure!(meta.is_file(), "special file: {}", rel.display());
            hash.update([0]);
            hash.update(meta.len().to_le_bytes());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                hash.update((meta.permissions().mode() & 0o777).to_le_bytes());
            }
            sum.files += 1;
            sum.bytes = sum.bytes.checked_add(meta.len()).context("size overflow")?;
            if let Some(to) = to {
                migration::copy_into(&from, &mut fs::File::create_new(to)?)?;
            }
            if hash_files {
                let n = io::copy(&mut fs::File::open(&from)?, &mut hash)?;
                ensure!(n == meta.len(), "SDK changed during verification");
            }
        }
    }
    if hash_files {
        sum.sha256 = Some(format!("{:x}", hash.finalize()));
    }
    Ok(sum)
}

fn source_root(source: &Path, tool: Tool, sdk: &Path) -> Result<PathBuf> {
    let mut root = guard::directory(source)?;
    if tool == Tool::Jdk && root.join("Contents/Home").try_exists()? {
        root = guard::checked(&root, Path::new("Contents/Home"))?;
    }
    ensure!(
        root.parent().is_some()
            && !root.starts_with(sdk)
            && !root
                .ancestors()
                .filter_map(|p| p.file_name())
                .any(|s| migration::private(&s.to_string_lossy())),
        "select a standalone SDK distribution"
    );
    for parent in sdk.ancestors() {
        ensure!(
            !same_file::is_same_file(&root, parent)?,
            "SDK destination inside source"
        );
    }
    if let Ok(home) = crate::storage_scan::home() {
        ensure!(!home.starts_with(&root), "refusing to import the user home");
    }
    let broad = ["/usr", "/usr/local", "/opt", "/opt/homebrew", "/System"];
    ensure!(
        !broad.iter().any(|p| root == Path::new(p)),
        "select a single tool, not a shared installation prefix"
    );
    Ok(root)
}

pub(super) fn install(
    sdk: &Path,
    profile: &str,
    tool: Tool,
    version: &str,
    source: &Path,
    confirm: bool,
) -> Result<()> {
    let dest = version_dir(sdk, tool, version)?;
    guard::absent(&dest)?;
    let source = source_root(source, tool, sdk)?;
    let entry = launcher::inspect(&source, tool, profile)?;
    let plan = snapshot(&source, None, false, false)?;
    let available = fs2::available_space(sdk)?;
    let overhead = (plan.files + plan.directories + plan.links).saturating_mul(4096);
    let required = plan.bytes.saturating_add(overhead).saturating_add(8 << 20);
    if confirm {
        ensure!(available >= required, "insufficient space for SDK");
        let stage = tempfile::Builder::new().prefix(".sdk-").tempdir_in(sdk)?;
        let copied = snapshot(&source, Some(stage.path()), false, false)?;
        ensure!(copied == plan, "SDK changed after planning");
        let contents = snapshot(&source, None, true, false)?;
        ensure!(
            snapshot(stage.path(), None, true, false)? == contents,
            "staged SDK failed verification"
        );
        launcher::inspect(stage.path(), tool, profile)?;
        let receipt = Receipt {
            schema: 1,
            profile: profile.to_owned(),
            tool,
            version: version.to_owned(),
            contents,
        };
        guard::new_file(
            &stage.path().join(RECEIPT),
            &serde_json::to_vec_pretty(&receipt)?,
        )?;
        version_parent(sdk, tool, true)?;
        guard::absent(&dest)?;
        fs::rename(stage.path(), &dest)?;
    }
    output::json(&serde_json::json!({
        "profile": profile, "tool": tool, "version": version, "launcher": entry,
        "source": source, "destination": dest, "files": plan.files, "links": plan.links,
        "bytes": plan.bytes, "available_bytes": available, "required_bytes": required,
        "enough_space": available >= required, "imported": confirm, "selected": false
    }))
}

pub(super) fn verify(dir: &Path, profile: &str, tool: Tool, version: &str) -> Result<()> {
    let root = guard::directory(dir)?;
    let receipt: Receipt = serde_json::from_slice(&guard::small_file(&root.join(RECEIPT), 4096)?)?;
    ensure!(
        receipt.schema == 1
            && receipt.profile == profile
            && receipt.tool == tool
            && receipt.version == version,
        "SDK receipt does not match this version"
    );
    launcher::inspect(&root, tool, profile)?;
    let contents = snapshot(&root, None, true, true)?;
    ensure!(contents == receipt.contents, "SDK contents changed");
    output::json(&serde_json::json!({
        "verified": true, "tool": tool, "version": version, "contents": contents
    }))
}
