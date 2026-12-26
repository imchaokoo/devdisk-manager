//! Read-only home inventory projection. Never use projected paths to authorize a copy.
use crate::{
    guard,
    manifest::{self, Disk, MARKER},
    session,
    storage_scan::{self, format_bytes, Advice, Entry},
};
use anyhow::{Context, Result};
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    copy_bytes: u64,
    review_bytes: u64,
    rebuildable_bytes: u64,
    kept_local_bytes: u64,
    blocked_entries: usize,
}

#[derive(Serialize)]
struct Projection {
    name: String,
    source: PathBuf,
    destination: PathBuf,
    bytes: u64,
    advice: &'static str,
    action: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Inventory {
    disk_root: PathBuf,
    profile: String,
    summary: Summary,
    entries: Vec<Projection>,
    blocked_reasons: Vec<String>,
}

// Resolve existing ancestors even when the future disk directory is absent.
fn projected_root(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut ancestor = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => {
                let mut root = guard::directory(ancestor)?;
                for name in missing.into_iter().rev() {
                    root.push(name);
                }
                return Ok(root);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                missing.push(ancestor.file_name().context("ambiguous disk path")?);
                ancestor = ancestor.parent().context("missing disk parent")?;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn build(home: &Path, root: &Path, profile: &str, entries: Vec<Entry>) -> Result<Inventory> {
    let disk_root = projected_root(root)?;
    let base = if disk_root.join(MARKER).try_exists()? {
        Disk::open(&disk_root)?.profile(profile)?
    } else {
        manifest::profile_path(&disk_root, profile)?
    };
    let mut result = Inventory {
        disk_root,
        profile: profile.to_owned(),
        summary: Summary::default(),
        entries: Vec::new(),
        blocked_reasons: Vec::new(),
    };
    for item in entries {
        let reason = if item.skipped > 0 {
            Some("incomplete scan or linked paths")
        } else if !item.path.starts_with(home) {
            Some("source is outside the home directory")
        } else if result.disk_root.starts_with(&item.path) {
            Some("destination is inside source")
        } else {
            None
        };
        if let Some(reason) = reason {
            result
                .blocked_reasons
                .push(format!("{}: {reason}", item.name));
            continue;
        }
        let relative = item.path.strip_prefix(home)?;
        let summary = &mut result.summary;
        let (total, destination, advice, action) = match item.advice {
            Advice::CopyCandidate => (
                &mut summary.copy_bytes,
                base.join("Imports").join(relative),
                "copy candidate",
                "copy candidate",
            ),
            Advice::ReviewRequired => (
                &mut summary.review_bytes,
                base.join("Imports").join(relative),
                "review required",
                "manual review; not selected",
            ),
            Advice::CacheRebuildable => (
                &mut summary.rebuildable_bytes,
                base.join("Cache").join(relative),
                "rebuildable cache",
                "optional cache; not selected",
            ),
            Advice::KeepLocal => (
                &mut summary.kept_local_bytes,
                item.path.clone(),
                "keep local",
                "keep local; never migrate automatically",
            ),
        };
        *total = total.checked_add(item.bytes).context("size overflow")?;
        result.entries.push(Projection {
            name: item.name,
            source: item.path,
            destination,
            bytes: item.bytes,
            advice,
            action,
        });
    }
    result.summary.blocked_entries = result.blocked_reasons.len();
    Ok(result)
}

pub fn preview(root: &Path, home: Option<&Path>, profile: Option<&str>, json: bool) -> Result<()> {
    let include_system = home.is_none();
    let home = match home {
        Some(path) => guard::directory(path)?,
        None => storage_scan::home()?,
    };
    let profile = profile.or(session::host_profile()).unwrap_or("mac-arm64");
    let report = storage_scan::scan(&home, include_system)?;
    let plan = build(&home, root, profile, report.entries)?;
    if json {
        return crate::output::json(&plan);
    }
    println!("只读迁移预估 · {} · {}", plan.disk_root.display(), profile);
    for item in &plan.entries {
        println!(
            "{}  {}  {}\n  {} → {}",
            item.name,
            format_bytes(item.bytes),
            item.action,
            item.source.display(),
            item.destination.display()
        );
    }
    let s = plan.summary;
    println!(
        "候选 {}  待复核 {}  可重建 {}  留在本机 {}  阻止 {} 项",
        format_bytes(s.copy_bytes),
        format_bytes(s.review_bytes),
        format_bytes(s.rebuildable_bytes),
        format_bytes(s.kept_local_bytes),
        s.blocked_entries
    );
    for reason in plan.blocked_reasons {
        println!("  BLOCKED: {reason}");
    }
    println!("候选仅为容量估算，复制前还需逐项检查文件和可用空间。");
    Ok(())
}
