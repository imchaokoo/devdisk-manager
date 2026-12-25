use super::{child, directory, hash, path, settings, valid_file, MAX_FILE, MAX_SNAPSHOT, SETTINGS};
use crate::guard;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

const UNDO: &str = ".devdisk-ide-undo";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Undo {
    profile: String,
    file: String,
    original: Option<String>,
    expected: String,
}

fn digest(value: Option<&str>) -> String {
    value
        .map(|s| hash(s.as_bytes()))
        .unwrap_or_else(|| "absent".to_owned())
}

pub(super) fn read(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(_) => Ok(Some(String::from_utf8(guard::small_file(path, MAX_FILE)?)?)),
    }
}

fn target(dir: &Path, file: &str, create: bool) -> Result<PathBuf> {
    if let Some((folder, _)) = file.split_once('/') {
        if child(dir, folder)?.is_none() && create {
            fs::create_dir(dir.join(folder))?;
            guard::directory(&dir.join(folder))?;
        }
    }
    Ok(dir.join(file))
}

fn desired(file: &str, text: &str, before: Option<&str>) -> Result<String> {
    let result = if file == SETTINGS {
        settings::merge(before.unwrap_or("{}"), text)?
    } else {
        text.to_owned()
    };
    ensure!(
        result.len() <= MAX_FILE as usize,
        "merged settings too large"
    );
    Ok(result)
}

pub(super) fn preview(dir: &Path, file: &str, text: &str) -> Result<&'static str> {
    let before = read(&target(dir, file, false)?)?;
    let after = desired(file, text, before.as_deref())?;
    Ok(match before {
        None => "create",
        Some(current) if current == after => "unchanged",
        Some(_) if file == SETTINGS => "merge",
        Some(_) => "replace",
    })
}

fn save_undo(home: &Path, undo: &Undo) -> Result<String> {
    if child(home, UNDO)?.is_none() {
        fs::create_dir(home.join(UNDO))?;
    }
    let base = guard::directory(&home.join(UNDO))?;
    let data = serde_json::to_vec(undo)?;
    let id = hash(&data);
    let backup = path(&base, &id)?;
    if !backup.try_exists()? {
        guard::new_file(&backup, &data)?;
    }
    ensure!(
        guard::small_file(&backup, MAX_SNAPSHOT)? == data,
        "invalid local backup"
    );
    Ok(id)
}

fn change(home: &Path, undo: Undo, after: Option<&str>, confirm: bool) -> Result<Value> {
    let dir = directory(home, &undo.profile)?;
    let dest = target(&dir, &undo.file, false)?;
    let mut report = json!({
        "target":dest,"before":digest(undo.original.as_deref()),"after":undo.expected,
        "changed":false, "wouldChange":undo.original.as_deref() != after
    });
    if !confirm || undo.original.as_deref() == after {
        return Ok(report);
    }
    let id = save_undo(home, &undo)?;
    let dest = target(&dir, &undo.file, true)?;
    let unchanged = || -> Result<()> {
        ensure!(
            target(&dir, &undo.file, false)? == dest && read(&dest)? == undo.original,
            "target changed during restore"
        );
        Ok(())
    };
    if let Some(text) = after {
        let mut staged = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
        staged.write_all(text.as_bytes())?;
        staged.as_file().sync_all()?;
        unchanged()?;
        if undo.original.is_none() {
            staged.persist_noclobber(&dest)?;
        } else {
            staged.persist(&dest)?;
        }
    } else {
        unchanged()?;
        fs::remove_file(&dest)?;
    }
    ensure!(
        read(&dest)?.as_deref() == after,
        "verification failed, local backup {id}"
    );
    report["changed"] = json!(true);
    report["undo"] = json!(id);
    Ok(report)
}

pub(super) fn apply(
    home: &Path,
    profile: &str,
    file: &str,
    text: &str,
    confirm: bool,
) -> Result<Value> {
    valid_file(profile, file)?;
    let dir = directory(home, profile)?;
    let original = read(&target(&dir, file, false)?)?;
    let after = desired(file, text, original.as_deref())?;
    let undo = Undo {
        profile: profile.to_owned(),
        file: file.to_owned(),
        original,
        expected: digest(Some(&after)),
    };
    change(home, undo, Some(&after), confirm)
}

pub(super) fn rollback(home: &Path, id: &str, confirm: bool) -> Result<Value> {
    let base = child(home, UNDO)?.context("missing local undo directory")?;
    let data = guard::small_file(&path(&base, id)?, MAX_SNAPSHOT)?;
    ensure!(hash(&data) == id, "invalid undo checksum");
    let undo: Undo = serde_json::from_slice(&data)?;
    valid_file(&undo.profile, &undo.file)?;
    let dir = directory(home, &undo.profile)?;
    let current = read(&target(&dir, &undo.file, false)?)?;
    ensure!(
        digest(current.as_deref()) == undo.expected,
        "本机配置已有新修改，已停止回滚"
    );
    let redo = Undo {
        profile: undo.profile,
        file: undo.file,
        original: current,
        expected: digest(undo.original.as_deref()),
    };
    change(home, redo, undo.original.as_deref(), confirm)
}
