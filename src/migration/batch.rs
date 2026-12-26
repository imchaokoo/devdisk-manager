//! A batch never accepts source paths from the destination disk. On retry,
//! rebuild the selection locally and verify it against the original inventory.
use super::{
    copy_into, digest, entries, inspect, permitted, verify, Plan, Receipt, PENDING, RECEIPT,
};
use crate::{guard, manifest::Disk, output, session, storage_scan};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::Instant,
};

const JOURNAL: &str = ".devdisk-batch.json";
const PARTIAL: &[u8] = b"INCOMPLETE\n";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema: u8,
    disk_id: String,
    profile: String,
    id: String,
    sources: BTreeMap<String, Receipt>,
}

#[derive(Serialize)]
struct Batch {
    directory: PathBuf,
    items: BTreeMap<String, Plan>,
    available_bytes: u64,
    required_bytes: u64,
    reused_files: u64,
    reused_bytes: u64,
    ready: bool,
    verified: bool,
    #[serde(skip)]
    journal: Option<Journal>,
}

pub fn run(disk: &Disk, id: &str, names: &[String], resume: bool, confirm: bool) -> Result<bool> {
    let _lease = disk.lock(confirm)?;
    let home = storage_scan::home()?;
    let mut batch = prepare(disk, &home, id, names, resume)?;
    if confirm {
        ensure!(batch.ready, "blocked files or insufficient free space");
        let mut last = Instant::now();
        batch.execute(disk, id, resume, |done, total| {
            if done == total || last.elapsed().as_secs() >= 1 {
                eprintln!("文件进度 {done}/{total}");
                last = Instant::now();
            }
            Ok(())
        })?;
    }
    output::json(&batch)?;
    Ok(batch.ready)
}

fn prepare(disk: &Disk, home: &Path, id: &str, names: &[String], resume: bool) -> Result<Batch> {
    ensure!(
        (1..=48).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "batch ID requires 1-48 ASCII letters, digits or hyphens"
    );
    ensure!(!names.is_empty(), "no sources selected");
    let profile = session::Environment::read(disk, None)?;
    let imports = profile.directory.join("Imports");
    let directory = imports.join(format!("batch-{id}"));
    let previous = if resume {
        guard::directory(&directory)?;
        let data = guard::small_file(&directory.join(JOURNAL), 16 * 1024)?;
        let journal: Journal = serde_json::from_slice(&data)?;
        ensure!(
            journal.schema == 1
                && journal.disk_id == disk.marker.disk_id
                && journal.profile == profile.profile
                && journal.id == id
                && journal.sources.len() == names.len(),
            "batch identity or selection changed"
        );
        Some(journal)
    } else {
        guard::absent(&directory)?;
        None
    };
    let mut batch = Batch {
        items: BTreeMap::new(),
        available_bytes: fs2::available_space(&imports)?,
        required_bytes: 0,
        reused_files: 0,
        reused_bytes: 0,
        directory,
        ready: true,
        verified: false,
        journal: None,
    };
    for name in names {
        let (key, path) = storage_scan::copy_source(home, name)?;
        ensure!(!batch.items.contains_key(key), "duplicate selection: {key}");
        let target = batch.directory.join(key);
        let plan = inspect(&path, target, &imports, false)?;
        let (files, bytes) = if let Some(journal) = &previous {
            let expected = journal.sources.get(key).context("selection changed")?;
            ensure!(
                plan.blocked_entries == 0,
                "source now contains blocked files"
            );
            ensure!(&digest(&path, false)? == expected, "source changed: {key}");
            check_existing(&plan, expected)?
        } else {
            (0, 0)
        };
        batch.reused_files += files;
        batch.reused_bytes += bytes;
        batch.required_bytes = batch
            .required_bytes
            .checked_add(plan.required_bytes.saturating_sub(bytes))
            .context("batch size overflow")?;
        batch.ready &= plan.blocked_entries == 0;
        batch.items.insert(key.to_owned(), plan);
    }
    batch.ready &= batch.required_bytes <= batch.available_bytes;
    batch.journal = previous;
    Ok(batch)
}

// If a file was already published, it must match its source byte for byte.
// Never truncate or replace a pre-existing file, even after a crash.
fn check_existing(plan: &Plan, expected: &Receipt) -> Result<(u64, u64)> {
    let dest = &plan.destination;
    if !dest.try_exists()? {
        guard::absent(dest)?;
        return Ok((0, 0));
    }
    guard::directory(dest)?;
    if !dest.join(PENDING).try_exists()? {
        ensure!(&verify(dest)? == expected, "completed backup differs");
        return Ok((expected.files, expected.bytes));
    }
    ensure!(
        guard::small_file(&dest.join(PENDING), 32)? == PARTIAL,
        "invalid partial marker"
    );
    if dest.join(RECEIPT).try_exists()? {
        let stored: Receipt =
            serde_json::from_slice(&guard::small_file(&dest.join(RECEIPT), 4096)?)?;
        ensure!(
            &stored == expected && &digest(dest, true)? == expected,
            "invalid receipt"
        );
        return Ok((expected.files, expected.bytes));
    }
    let (mut files, mut bytes) = (0, 0);
    for item in entries(dest, true) {
        let entry = item?;
        let rel = entry.path().strip_prefix(dest)?;
        let path = guard::checked(dest, rel)?;
        let from = guard::checked(&plan.source, rel)?;
        let m = fs::symlink_metadata(&path)?;
        ensure!(permitted(&entry, &m), "unsupported partial entry");
        if m.is_file() {
            ensure!(from.is_file(), "source type changed");
            ensure!(
                file_hash(&path)? == file_hash(&from)?,
                "partial file changed"
            );
            files += 1;
            bytes += m.len();
        } else {
            ensure!(from.is_dir(), "source directory changed");
        }
    }
    Ok((files, bytes))
}

fn file_hash(path: &Path) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hash.finalize().into())
}

impl Batch {
    fn execute(
        &mut self,
        disk: &Disk,
        id: &str,
        resume: bool,
        mut progress: impl FnMut(u64, u64) -> Result<()>,
    ) -> Result<()> {
        ensure!(self.ready, "batch is not ready");
        let journal = if resume {
            self.journal.take().context("missing resume journal")?
        } else {
            // Calculate all original fingerprints before touching the destination.
            let mut sources = BTreeMap::new();
            for (key, plan) in &self.items {
                let receipt = digest(&plan.source, false)?;
                ensure!(
                    (receipt.files, receipt.directories, receipt.bytes)
                        == (plan.files, plan.directories, plan.bytes),
                    "source changed during preparation"
                );
                sources.insert(key.clone(), receipt);
            }
            let journal = Journal {
                schema: 1,
                disk_id: disk.marker.disk_id.clone(),
                profile: session::Environment::read(disk, None)?.profile,
                id: id.to_owned(),
                sources,
            };
            fs::create_dir(&self.directory)?;
            guard::new_file(
                &self.directory.join(JOURNAL),
                &serde_json::to_vec(&journal)?,
            )?;
            journal
        };
        let total = self.items.values().map(|p| p.files).sum();
        let mut done = self.reused_files;
        progress(done, total)?;
        for (key, plan) in &self.items {
            eprintln!("正在检查并复制 {key}");
            let expected = journal.sources.get(key).context("missing fingerprint")?;
            copy_item(&self.directory, plan, expected, || {
                done += 1;
                progress(done, total)
            })
            .with_context(|| format!("batch {id}, item {key}"))?;
        }
        self.verified = true;
        Ok(())
    }
}

fn copy_item(
    staging: &Path,
    plan: &Plan,
    expected: &Receipt,
    mut published: impl FnMut() -> Result<()>,
) -> Result<()> {
    let dest = &plan.destination;
    let pending = dest.join(PENDING);
    let receipt = dest.join(RECEIPT);
    if dest.try_exists()? {
        guard::directory(dest)?;
        if !pending.try_exists()? {
            ensure!(&verify(dest)? == expected, "completed backup differs");
            return Ok(());
        }
    } else {
        fs::create_dir(dest)?;
        guard::new_file(&pending, PARTIAL)?;
    }
    ensure!(
        guard::small_file(&pending, 32)? == PARTIAL,
        "invalid partial marker"
    );
    for item in entries(&plan.source, false) {
        let entry = item?;
        let rel = entry.path().strip_prefix(&plan.source)?;
        let from = guard::checked(&plan.source, rel)?;
        let m = fs::symlink_metadata(&from)?;
        ensure!(permitted(&entry, &m), "source changed after planning");
        let dir = guard::checked(dest, rel.parent().unwrap())?;
        let to = dir.join(entry.file_name());
        if to.try_exists()? {
            let existing = fs::symlink_metadata(&to)?;
            ensure!(
                !guard::linked(&existing)
                    && existing.is_dir() == m.is_dir()
                    && existing.is_file() == m.is_file(),
                "unexpected destination entry"
            );
        } else if m.is_dir() {
            fs::create_dir(&to)?;
        } else {
            // Only publish fully written files. An interrupted temporary file
            // lives outside the backup tree and is never trusted on restart.
            let mut temp = tempfile::NamedTempFile::new_in(staging)?;
            copy_into(&from, temp.as_file_mut())?;
            temp.persist_noclobber(&to)?;
            published()?;
        }
    }
    ensure!(
        &digest(&plan.source, false)? == expected && &digest(dest, true)? == expected,
        "batch verification failed, source and partial copy preserved"
    );
    if receipt.try_exists()? {
        let stored: Receipt = serde_json::from_slice(&guard::small_file(&receipt, 4096)?)?;
        ensure!(&stored == expected, "receipt changed");
    } else {
        guard::new_file(&receipt, &serde_json::to_vec_pretty(expected)?)?;
    }
    fs::remove_file(pending)?;
    Ok(())
}

// The demo never takes a home or volume from the caller. Only disposable
// fixture files can reach the simulated interruption.
fn interrupted_demo() -> Result<(tempfile::TempDir, Disk, Vec<String>, PathBuf)> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    fs::create_dir_all(home.join("books/notes"))?;
    fs::write(home.join("books/notes/1"), b"abc")?;
    fs::write(home.join("books/notes/2"), b"def")?;
    fs::create_dir(home.join("知识库"))?;
    fs::write(home.join("知识库/3"), b"ghi")?;
    let disk = crate::simulator::create(&home.join("disk"))?;
    let names = vec!["Books".to_owned(), "Knowledge".to_owned()];
    let mut batch = prepare(&disk, home, "test", &names, false)?;
    let mut stopped = false;
    let result = batch.execute(&disk, "test", false, |n, _| {
        stopped = n == 1;
        ensure!(!stopped, "simulated interruption");
        Ok(())
    });
    if !stopped {
        result?;
        anyhow::bail!("did not reach the expected interruption");
    }
    let dest = &batch.directory;
    ensure!(
        result.is_err()
            && dest.join("Books/notes/1").is_file()
            && verify(&dest.join("Books")).is_err()
            && !dest.join("Books/notes/2").exists()
            && !dest.join("Knowledge").exists(),
        "unexpected intermediate state"
    );
    Ok((temp, disk, names, batch.directory))
}

pub fn self_test() -> Result<()> {
    let (temp, disk, names, dest) = interrupted_demo()?;
    let home = temp.path();
    let profiles = ["mac-arm64", "mac-x64", "windows-x64"];
    for profile in profiles {
        session::Environment::read(&disk, Some(profile))?;
    }
    let mut retry = prepare(&disk, home, "test", &names, true)?;
    ensure!(retry.reused_files == 1, "expected one reusable file");
    retry.execute(&disk, "test", true, |_, _| Ok(()))?;
    for name in names {
        let backup = dest.join(&name);
        let restored = home.join(format!("restored-{name}"));
        let expected = verify(&backup)?;
        let actual = super::execute(&backup, &restored, true)?;
        ensure!(actual == expected, "restore verification failed");
    }
    ensure!(
        fs::read(home.join("books/notes/1"))? == b"abc"
            && fs::read(home.join("books/notes/2"))? == b"def"
            && fs::read(home.join("知识库/3"))? == b"ghi",
        "source files changed"
    );
    crate::probe::rehearse(&disk)?;
    temp.close()?;
    output::json(&serde_json::json!({
        "self_test": "passed",
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "process_arch": std::env::consts::ARCH,
        "simulated_reconnect": "verified",
        "simulated_profiles": profiles,
        "reused_files": retry.reused_files,
        "verified_files": 3,
        "restored_directories": 2,
        "originals_preserved": true,
        "physical_disk_tested": false
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator;

    #[test]
    fn resume_keeps_verified_files_and_finishes_remaining_sources() {
        let (temp, disk, names, dest) = interrupted_demo().unwrap();
        let mut retry = prepare(&disk, temp.path(), "test", &names, true).unwrap();
        assert_eq!((retry.reused_files, retry.reused_bytes), (1, 3));
        let mut history = Vec::new();
        retry
            .execute(&disk, "test", true, |done, total| {
                history.push((done, total));
                Ok(())
            })
            .unwrap();
        assert_eq!(history, [(1, 3), (2, 3), (3, 3)]);
        assert!(retry.verified);
        for name in names {
            verify(&dest.join(name)).unwrap();
        }
        assert!(temp.path().join("books/notes/1").is_file());
    }

    #[test]
    fn changed_source_selection_and_damaged_partial_are_rejected() {
        let (temp, disk, names, dest) = interrupted_demo().unwrap();
        let home = temp.path();
        assert!(prepare(&disk, home, "test", &names[..1], true).is_err());
        fs::write(home.join("知识库/3"), "XYZ").unwrap();
        assert!(prepare(&disk, home, "test", &names, true).is_err());
        fs::write(home.join("知识库/3"), "ghi").unwrap();
        fs::write(dest.join("Books/notes/1"), "XYZ").unwrap();
        assert!(prepare(&disk, home, "test", &names, true).is_err());
        assert!(!dest.join("Books/notes/2").exists());
        assert!(!dest.join("Knowledge").exists());
    }

    #[test]
    fn changing_disk_id_disables_resume() {
        let (temp, disk, names, _) = interrupted_demo().unwrap();
        let other = simulator::create(&temp.path().join("other")).unwrap();
        let mut swapped = disk;
        swapped.marker = other.marker;
        assert!(prepare(&swapped, temp.path(), "test", &names, true).is_err());
    }
}
