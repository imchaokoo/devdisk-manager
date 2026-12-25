//! Portable, explicit templates. Host rollback revisions stay local.
use crate::{
    guard,
    manifest::{nonce, Disk},
    output,
    session::Environment,
    storage_scan,
};
use anyhow::{ensure, Context, Result};
use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Subcommand)]
pub enum Action {
    /// 将已检查的非私密配置保存为一个新版本
    Backup {
        root: PathBuf,
        kind: Kind,
        #[arg(long)]
        confirm: bool,
    },
    /// 预览或应用指定版本，先在本机留存原配置
    Apply {
        root: PathBuf,
        kind: Kind,
        revision: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 无需插盘，回退指定的本机版本
    Rollback {
        kind: Kind,
        revision: String,
        #[arg(long)]
        confirm: bool,
    },
}

const LIMIT: u64 = 1024 * 1024;
#[derive(Clone, Copy, Debug, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Editorconfig,
    Gitignore,
    VscodeKeys,
}

impl Kind {
    fn relative(self) -> &'static Path {
        Path::new(match self {
            Self::Editorconfig => ".editorconfig",
            Self::Gitignore => ".gitignore_global",
            Self::VscodeKeys if cfg!(target_os = "macos") => {
                "Library/Application Support/Code/User/keybindings.json"
            }
            Self::VscodeKeys if cfg!(windows) => "AppData/Roaming/Code/User/keybindings.json",
            Self::VscodeKeys => ".config/Code/User/keybindings.json",
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    kind: Kind,
    text: Option<String>,
    checksum: String,
    // Only local rollback files have a precondition.
    expected: Option<String>,
}
fn checksum(text: Option<&str>) -> String {
    text.map(|t| format!("{:x}", Sha256::digest(t.as_bytes())))
        .unwrap_or_else(|| "absent".into())
}
fn local(home: &Path, kind: Kind) -> Result<PathBuf> {
    let rel = kind.relative();
    let parent = guard::checked(home, rel.parent().unwrap())?;
    Ok(parent.join(rel.file_name().unwrap()))
}
fn read(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(_) => Ok(Some(String::from_utf8(guard::small_file(path, LIMIT)?)?)),
    }
}
fn name(dir: &Path, kind: Kind, id: &str) -> Result<PathBuf> {
    ensure!(
        !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_digit() || c == b'-'),
        "invalid revision"
    );
    Ok(dir.join(format!(".devdisk-{kind:?}-{id}.json")))
}
fn check_template(value: &str) -> Result<()> {
    let s = value.to_ascii_lowercase();
    ensure!(
        value.len() <= LIMIT as usize
            && !value.contains('\0')
            && ![
                "private key",
                "password",
                "bearer ",
                "api_key",
                "apikey",
                "access_token",
                "sendsequenc",
                "runcommands",
                "workbench.action.tasks"
            ]
            .iter()
            .any(|word| s.contains(word)),
        "review this template locally, potentially sensitive or executable content"
    );
    Ok(())
}
fn save(dir: &Path, kind: Kind, text: Option<String>, expected: Option<String>) -> Result<String> {
    let id = nonce();
    let data = Snapshot {
        kind,
        checksum: checksum(text.as_deref()),
        text,
        expected,
    };
    guard::new_file(&name(dir, kind, &id)?, &serde_json::to_vec_pretty(&data)?)?;
    Ok(id)
}
fn load(dir: &Path, kind: Kind, id: &str) -> Result<Snapshot> {
    let snap: Snapshot =
        serde_json::from_slice(&guard::small_file(&name(dir, kind, id)?, LIMIT * 7)?)?;
    ensure!(
        snap.kind == kind && snap.checksum == checksum(snap.text.as_deref()),
        "invalid configuration revision"
    );
    Ok(snap)
}

fn install(home: &Path, kind: Kind, snap: Snapshot, confirm: bool) -> Result<serde_json::Value> {
    let path = local(home, kind)?;
    let dir = path.parent().unwrap();
    let before = read(&path)?;
    let current = checksum(before.as_deref());
    if let Some(expected) = &snap.expected {
        ensure!(
            current == *expected,
            "local file changed after applying, refusing rollback"
        );
    } else {
        check_template(snap.text.as_deref().context("empty template")?)?;
    }
    let mut result =
        serde_json::json!({"target":path,"before":current,"after":snap.checksum,"changed":false});
    if !confirm || before == snap.text {
        return Ok(result);
    }
    // Never take a target path from removable media.
    let undo = save(dir, kind, before.clone(), Some(snap.checksum))?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    if let Some(text) = &snap.text {
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
    }
    ensure!(read(&path)? == before, "target changed during operation");
    if snap.text.is_some() {
        if before.is_some() {
            temp.persist(&path)?;
        } else {
            temp.persist_noclobber(&path)?;
        }
    } else {
        // The original file did not exist. Preserve the current text in the
        // local undo snapshot before returning the path to its absent state.
        fs::remove_file(&path)?;
    }
    result["rollback_revision"] = undo.into();
    result["changed"] = true.into();
    Ok(result)
}

fn templates(root: &Path) -> Result<(fs::File, PathBuf)> {
    let disk = Disk::open(root)?;
    let lease = disk.lock(false)?;
    let dir = Environment::read(&disk, None)?.directory.join("Templates");
    Ok((lease, dir))
}

pub fn run(action: Action) -> Result<()> {
    let home = storage_scan::home()?;
    match action {
        Action::Backup {
            root,
            kind,
            confirm,
        } => {
            let (_lease, dir) = templates(&root)?;
            let path = local(&home, kind)?;
            let text = read(&path)?.context("no local configuration to back up")?;
            check_template(&text)?;
            let mut report = serde_json::json!({"source":path,"folder":dir,"bytes":text.len(),"sha256":checksum(Some(&text))});
            if confirm {
                report["revision"] = save(&dir, kind, Some(text), None)?.into();
            }
            output::json(&report)
        }
        Action::Apply {
            root,
            kind,
            revision,
            confirm,
        } => {
            let (_lease, dir) = templates(&root)?;
            let snap = load(&dir, kind, &revision)?;
            ensure!(snap.expected.is_none(), "expected an exported template");
            output::json(&install(&home, kind, snap, confirm)?)
        }
        Action::Rollback {
            kind,
            revision,
            confirm,
        } => {
            let path = local(&home, kind)?;
            let snap = load(path.parent().unwrap(), kind, &revision)?;
            ensure!(snap.expected.is_some(), "expected a local rollback file");
            output::json(&install(&home, kind, snap, confirm)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_change_is_reversible_but_cannot_clobber_later_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let kind = Kind::Editorconfig;
        let path = local(home, kind).unwrap();
        fs::write(&path, "before").unwrap();
        let v = save(home, kind, Some("after".into()), None).unwrap();
        install(home, kind, load(home, kind, &v).unwrap(), false).unwrap();
        assert_eq!(read(&path).unwrap().unwrap(), "before");
        let r = install(home, kind, load(home, kind, &v).unwrap(), true).unwrap();
        let id = r["rollback_revision"].as_str().unwrap();
        fs::write(&path, "new edits").unwrap();
        assert!(install(home, kind, load(home, kind, id).unwrap(), true).is_err());
        assert_eq!(read(&path).unwrap().unwrap(), "new edits");
        fs::write(&path, "after").unwrap();
        install(home, kind, load(home, kind, id).unwrap(), true).unwrap();
        assert_eq!(read(&path).unwrap().unwrap(), "before");
    }
    #[test]
    fn rejects_invalid_ids_and_sensitive_text() {
        assert!(name(Path::new("."), Kind::Editorconfig, "../bad").is_err());
        assert!(check_template("api_key = example").is_err());
    }
}
