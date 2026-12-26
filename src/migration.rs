use crate::{
    guard,
    manifest::{Disk, MARKER},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

pub mod batch;

const PENDING: &str = ".devdisk-partial";
const RECEIPT: &str = ".devdisk-receipt.json";

#[derive(Debug, Serialize)]
pub struct Plan {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub files: u64,
    pub directories: u64,
    pub bytes: u64,
    pub available_bytes: u64,
    pub required_bytes: u64,
    pub enough_space: bool,
    pub blocked_entries: u64,
    pub first_blocker: Option<PathBuf>,
}
#[derive(Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    schema: u8,
    files: u64,
    bytes: u64,
    directories: u64,
    sha256: String,
}

pub(crate) fn private(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        ".ssh"
            | ".gnupg"
            | ".aws"
            | ".kube"
            | ".docker"
            | ".codex"
            | ".claude"
            | ".pi"
            | ".mcp"
            | "mcp.json"
            | ".mcp.json"
            | "gradle.properties"
            | ".devdisk-batch.json"
            | ".m2"
            | ".cargo"
            | ".npmrc"
            | ".netrc"
            | ".pypirc"
            | ".git"
            | ".git-credentials"
            | "credentials"
            | "credentials.toml"
            | "credentials.json"
            | "auth.json"
            | "id_rsa"
            | "id_ed25519"
            | "settings-security.xml"
            | "com.tencent.xinwechat"
            | "com.tencent.weworkmac"
            | "com.bytedance.macos.feishu"
    ) || name == ".env"
        || name.starts_with(".env.")
        || [".pem", ".key", ".pfx", ".p12", ".jks", ".app"]
            .iter()
            .any(|s| name.ends_with(s))
}

fn parent(path: &Path) -> Result<PathBuf> {
    let p = path
        .parent()
        .context("expected a new destination below an existing directory")?;
    guard::directory(if p.as_os_str().is_empty() {
        Path::new(".")
    } else {
        p
    })
}

fn entries(root: &Path, receipt: bool) -> impl Iterator<Item = walkdir::Result<walkdir::DirEntry>> {
    WalkDir::new(root)
        .follow_root_links(false)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .filter(move |r| {
            !r.as_ref().is_ok_and(|e| {
                receipt && e.depth() == 1 && (e.file_name() == RECEIPT || e.file_name() == PENDING)
            })
        })
}

fn permitted(entry: &walkdir::DirEntry, m: &fs::Metadata) -> bool {
    !guard::linked(m)
        && (m.is_dir() || m.is_file())
        && entry.file_name().to_str().is_some_and(|s| {
            !private(s)
                && !s.eq_ignore_ascii_case(PENDING)
                && !s.eq_ignore_ascii_case(RECEIPT)
                && !s.eq_ignore_ascii_case(MARKER)
                && !s.contains(['\\', ':'])
        })
}

pub fn plan(src: &Path, dst: &Path, restore: bool) -> Result<Plan> {
    let parent = parent(dst)?;
    let destination = parent.join(dst.file_name().context("destination needs a name")?);
    guard::absent(&destination)?;
    inspect(src, destination, &parent, restore)
}

fn inspect(src: &Path, destination: PathBuf, parent: &Path, restore: bool) -> Result<Plan> {
    let source = guard::directory(src)?;
    ensure!(
        source.parent().is_some()
            && !source
                .ancestors()
                .filter_map(|p| p.file_name())
                .any(|s| private(&s.to_string_lossy())),
        "unsupported or sensitive source"
    );
    for ancestor in parent.ancestors() {
        ensure!(
            !same_file::is_same_file(ancestor, &source)?,
            "destination inside source"
        );
    }
    let available_bytes = fs2::available_space(parent)?;
    let mut plan = Plan {
        source: source.clone(),
        destination,
        files: 0,
        directories: 0,
        bytes: 0,
        available_bytes,
        required_bytes: 0,
        enough_space: false,
        blocked_entries: 0,
        first_blocker: None,
    };
    let mut walk = WalkDir::new(&source)
        .follow_root_links(false)
        .min_depth(1)
        .into_iter();
    while let Some(entry) = walk.next() {
        let entry = entry?;
        if restore && entry.depth() == 1 && entry.file_name() == RECEIPT {
            continue;
        }
        let m = fs::symlink_metadata(entry.path())?;
        if !permitted(&entry, &m) {
            plan.blocked_entries += 1;
            if plan.first_blocker.is_none() {
                plan.first_blocker = Some(entry.path().strip_prefix(&source)?.to_owned())
            }
            if entry.file_type().is_dir() {
                walk.skip_current_dir()
            }
        } else if m.is_file() {
            plan.files += 1;
            plan.bytes = plan.bytes.checked_add(m.len()).context("size overflow")?;
        } else {
            plan.directories += 1;
        }
    }
    let overhead = (plan.files + plan.directories + 2).saturating_mul(4096);
    plan.required_bytes = plan.bytes.saturating_add(overhead).saturating_add(8 << 20);
    plan.enough_space = plan.required_bytes <= available_bytes;
    Ok(plan)
}

fn digest(root: &Path, receipt: bool) -> Result<Receipt> {
    let mut hash = Sha256::new();
    let (mut files, mut directories, mut bytes) = (0, 0, 0);
    for item in entries(root, receipt) {
        let e = item?;
        let rel = e.path().strip_prefix(root)?;
        let path = guard::checked(root, rel)?;
        let m = fs::symlink_metadata(&path)?;
        ensure!(permitted(&e, &m), "unsupported file {}", rel.display());
        let name = rel.to_str().context("non-UTF8 path")?.replace('\\', "/");
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update([u8::from(m.is_file())]);
        if m.is_dir() {
            directories += 1;
            continue;
        }
        files += 1;
        hash.update(m.len().to_le_bytes());
        let mut file = fs::File::open(&path)?;
        let n = io::copy(&mut file, &mut hash)?;
        ensure!(m.len() == n, "file changed while verifying");
        bytes += n;
    }
    Ok(Receipt {
        schema: 1,
        files,
        bytes,
        directories,
        sha256: format!("{:x}", hash.finalize()),
    })
}

pub fn verify(path: &Path) -> Result<Receipt> {
    let root = guard::directory(path)?;
    guard::absent(&root.join(PENDING))
        .context("incomplete copy, keep the source and retry to another destination")?;
    let receipt: Receipt = serde_json::from_slice(&guard::small_file(&root.join(RECEIPT), 4096)?)?;
    ensure!(
        receipt == digest(&root, true)?,
        "backup contents have changed"
    );
    Ok(receipt)
}

fn disk_lock(path: &Path) -> Result<Option<fs::File>> {
    for root in path.ancestors() {
        if root.join(MARKER).try_exists()? {
            return Ok(Some(Disk::open(root)?.lock(false)?));
        }
    }
    Ok(None)
}

pub(crate) fn copy_into(from: &Path, output: &mut fs::File) -> Result<()> {
    let mut input = fs::File::open(from)?;
    let m = input.metadata()?;
    let copied = io::copy(&mut input, output)?;
    ensure!(copied == m.len(), "file changed while copying");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        output.set_permissions(fs::Permissions::from_mode(m.permissions().mode() & 0o777))?;
    }
    output.sync_all()?;
    Ok(())
}

pub fn execute(src: &Path, dst: &Path, restore: bool) -> Result<Receipt> {
    let plan = plan(src, dst, restore)?;
    ensure!(
        plan.blocked_entries == 0,
        "blocked entries, inspect plan before copying: {:?}",
        plan.first_blocker
    );
    ensure!(plan.enough_space, "insufficient available space");
    let _source = disk_lock(&plan.source)?;
    let _target = disk_lock(plan.destination.parent().unwrap())?;
    let before = if restore {
        Some(verify(&plan.source)?)
    } else {
        None
    };
    let target = &plan.destination;
    fs::create_dir(target)?;
    guard::new_file(&target.join(PENDING), b"INCOMPLETE\n")?;
    for item in entries(&plan.source, restore) {
        let e = item?;
        let rel = e.path().strip_prefix(&plan.source)?;
        let from = guard::checked(&plan.source, rel)?;
        let meta = fs::symlink_metadata(&from)?;
        ensure!(permitted(&e, &meta), "source changed after planning");
        let dir = guard::checked(target, rel.parent().unwrap())?;
        let to = dir.join(e.file_name());
        if meta.is_dir() {
            fs::create_dir(&to)?
        } else {
            copy_into(&from, &mut fs::File::create_new(&to)?)?
        }
    }
    let source = digest(&plan.source, restore)?;
    let full = digest(target, true)?;
    ensure!(
        source == full
            && (plan.files, plan.bytes, plan.directories)
                == (full.files, full.bytes, full.directories),
        "verification failed, partial copy retained"
    );
    if let Some(before) = before {
        ensure!(before == full, "backup changed during restore")
    } else {
        guard::new_file(&target.join(RECEIPT), &serde_json::to_vec_pretty(&full)?)?;
    }
    ensure!(
        guard::small_file(&target.join(PENDING), 32)? == b"INCOMPLETE\n",
        "unexpected progress marker"
    );
    fs::remove_file(target.join(PENDING))?;
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source");
        let dst = tmp.path().join("copy");
        fs::create_dir_all(src.join("空 格")).unwrap();
        fs::write(src.join("file"), b"abc").unwrap();
        (tmp, src, dst)
    }
    #[test]
    fn preview_copy_verify_restore_and_detect_edits() {
        let (tmp, src, dst) = setup();
        let plan = plan(&src, &dst, false).unwrap();
        assert_eq!((plan.files, plan.bytes, plan.directories), (1, 3, 1));
        assert!(!dst.exists());
        assert_eq!(execute(&src, &dst, false).unwrap(), verify(&dst).unwrap());
        let new = tmp.path().join("restore");
        execute(&dst, &new, true).unwrap();
        assert!(new.join("空 格").is_dir());
        assert!(!new.join(RECEIPT).exists());
        assert_eq!(fs::read(new.join("file")).unwrap(), b"abc");
        fs::write(dst.join("file"), b"xyz").unwrap();
        assert!(verify(&dst).is_err());
        assert!(execute(&dst, &tmp.path().join("bad"), true).is_err());
        assert_eq!(fs::read(src.join("file")).unwrap(), b"abc");
    }
    #[test]
    fn rejects_private_or_incomplete_copies() {
        let (_tmp, src, dst) = setup();
        fs::write(src.join(".env.local"), "not a real secret").unwrap();
        assert_eq!(plan(&src, &dst, false).unwrap().blocked_entries, 1);
        assert!(execute(&src, &dst, false).is_err());
        assert!(!dst.exists());
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join(PENDING), b"INCOMPLETE\n").unwrap();
        assert!(verify(&dst).is_err());
    }
    #[test]
    fn no_existing_or_nested_destination() {
        let (_tmp, src, dst) = setup();
        fs::create_dir(&dst).unwrap();
        assert!(execute(&src, &dst, false).is_err());
        assert!(plan(&src, &src.join("空 格/../new"), false).is_err());
        assert!(plan(&src, &src.join("new"), false).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn refuses_links_and_root_alias() {
        use std::os::unix::fs::symlink;
        let (temp, src, dst) = setup();
        let alias = temp.path().join("alias");
        symlink(&src, &alias).unwrap();
        assert!(plan(&alias, &dst, false).is_err());
        assert!(plan(&src, &alias.join("空 格/new"), false).is_err());
        symlink("/", src.join("link")).unwrap();
        assert!(execute(&src, &dst, false).is_err());
        assert!(!dst.exists());
    }
}
