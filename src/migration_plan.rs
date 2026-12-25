use std::path::{Path, PathBuf};

use crate::storage_scan::{MigrationAdvice, StorageReport};

#[derive(Debug, Clone)]
pub struct PlanEntry {
    pub name: String,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub bytes: u64,
    pub advice: MigrationAdvice,
    pub action: &'static str,
}

#[derive(Debug, Clone)]
pub struct MigrationPlan {
    pub disk_root: PathBuf,
    pub entries: Vec<PlanEntry>,
    pub copy_bytes: u64,
    pub review_bytes: u64,
    pub rebuildable_bytes: u64,
    pub kept_local_bytes: u64,
    pub blocked_entries: usize,
    pub blocked_reasons: Vec<String>,
}

pub fn build_plan(home: &Path, disk_root: &Path, report: &StorageReport) -> MigrationPlan {
    let mut plan = MigrationPlan {
        disk_root: disk_root.to_path_buf(),
        entries: Vec::new(),
        copy_bytes: 0,
        review_bytes: 0,
        rebuildable_bytes: 0,
        kept_local_bytes: 0,
        blocked_entries: 0,
        blocked_reasons: Vec::new(),
    };

    for item in &report.entries {
        if !item.readable {
            block(&mut plan, format!("{}: source contains unreadable paths", item.name));
            continue;
        }
        if disk_root.starts_with(&item.path) {
            block(&mut plan, format!("{}: destination is inside source", item.name));
            continue;
        }

        let relative = match item.path.strip_prefix(home) {
            Ok(path) => path,
            Err(_) => {
                block(&mut plan, format!("{}: source is outside home directory", item.name));
                continue;
            }
        };

        let (destination, action) = match item.advice {
            MigrationAdvice::CopyCandidate => {
                plan.copy_bytes = plan.copy_bytes.saturating_add(item.bytes);
                (disk_root.join("DevMac").join("Environment").join(relative), "copy candidate")
            }
            MigrationAdvice::ReviewRequired => {
                plan.review_bytes = plan.review_bytes.saturating_add(item.bytes);
                (disk_root.join("DevMac").join("Review").join(relative), "manual review; not selected")
            }
            MigrationAdvice::CacheRebuildable => {
                plan.rebuildable_bytes = plan.rebuildable_bytes.saturating_add(item.bytes);
                (disk_root.join("DevMac").join("Cache").join(relative), "optional cache; not selected")
            }
            MigrationAdvice::KeepLocal => {
                plan.kept_local_bytes = plan.kept_local_bytes.saturating_add(item.bytes);
                (item.path.clone(), "keep local; never migrate automatically")
            }
        };

        plan.entries.push(PlanEntry {
            name: item.name.clone(),
            source: item.path.clone(),
            destination,
            bytes: item.bytes,
            advice: item.advice,
            action,
        });
    }

    plan
}

fn block(plan: &mut MigrationPlan, reason: String) {
    plan.blocked_entries += 1;
    plan.blocked_reasons.push(reason);
}

pub fn render_text(plan: &MigrationPlan) -> String {
    let mut out = String::new();
    out.push_str("DevDisk migration plan (read-only; no files changed)\n");
    out.push_str(&format!("Target disk: {}\n", plan.disk_root.display()));
    out.push_str("------------------------------------------------------------\n");
    for entry in &plan.entries {
        out.push_str(&format!(
            "{:<30} {:>10}  {}\n  from: {}\n  to:   {}\n  advice: {}\n",
            entry.name,
            crate::storage_scan::format_bytes(entry.bytes),
            entry.action,
            entry.source.display(),
            entry.destination.display(),
            entry.advice.label()
        ));
    }
    out.push_str("------------------------------------------------------------\n");
    out.push_str(&format!("Copy candidates: {}\n", crate::storage_scan::format_bytes(plan.copy_bytes)));
    out.push_str(&format!("Needs review: {}\n", crate::storage_scan::format_bytes(plan.review_bytes)));
    out.push_str(&format!("Rebuildable cache: {}\n", crate::storage_scan::format_bytes(plan.rebuildable_bytes)));
    out.push_str(&format!("Kept local: {}\n", crate::storage_scan::format_bytes(plan.kept_local_bytes)));
    out.push_str(&format!("Blocked paths: {}\n", plan.blocked_entries));
    for reason in &plan.blocked_reasons {
        out.push_str(&format!("  BLOCKED: {}\n", reason));
    }
    out
}

pub fn render_json(plan: &MigrationPlan) -> String {
    let mut out = String::from("{\n  \"diskRoot\": \"");
    out.push_str(&escape(&plan.disk_root.to_string_lossy()));
    out.push_str("\",\n  \"summary\": {");
    out.push_str(&format!(
        "\n    \"copyBytes\": {},\n    \"reviewBytes\": {},\n    \"rebuildableBytes\": {},\n    \"keptLocalBytes\": {},\n    \"blockedEntries\": {}\n  }},\n  \"entries\": [",
        plan.copy_bytes, plan.review_bytes, plan.rebuildable_bytes, plan.kept_local_bytes, plan.blocked_entries
    ));
    for (index, entry) in plan.entries.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("\n    {\n      \"name\": \"");
        out.push_str(&escape(&entry.name));
        out.push_str("\",\n      \"source\": \"");
        out.push_str(&escape(&entry.source.to_string_lossy()));
        out.push_str("\",\n      \"destination\": \"");
        out.push_str(&escape(&entry.destination.to_string_lossy()));
        out.push_str("\",\n      \"bytes\": ");
        out.push_str(&entry.bytes.to_string());
        out.push_str(",\n      \"action\": \"");
        out.push_str(entry.action);
        out.push_str("\",\n      \"advice\": \"");
        out.push_str(entry.advice.label());
        out.push_str("\"\n    }");
    }
    out.push_str("\n  ],\n  \"blockedReasons\": [");
    for (index, reason) in plan.blocked_reasons.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!("\"{}\"", escape(reason)));
    }
    out.push_str("]\n}\n");
    out
}

fn escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage_scan::{DataKind, StorageEntry};

    fn entry(name: &str, path: &str, bytes: u64, advice: MigrationAdvice) -> StorageEntry {
        StorageEntry {
            name: name.into(),
            path: PathBuf::from(path),
            kind: DataKind::Development,
            advice,
            bytes,
            files: 1,
            readable: true,
        }
    }

    #[test]
    fn only_copy_candidates_contribute_to_default_copy_total() {
        let report = StorageReport {
            entries: vec![
                entry("workspace", "/home/user/workspace", 100, MigrationAdvice::CopyCandidate),
                entry("codex", "/home/user/.codex", 200, MigrationAdvice::ReviewRequired),
                entry("npmrc", "/home/user/.npmrc", 300, MigrationAdvice::KeepLocal),
                entry("cache", "/home/user/.npm", 400, MigrationAdvice::CacheRebuildable),
            ],
            total_bytes: 1000,
            unreadable_entries: 0,
        };
        let plan = build_plan(Path::new("/home/user"), Path::new("/Volumes/DevDisk"), &report);
        assert_eq!(plan.copy_bytes, 100);
        assert_eq!(plan.review_bytes, 200);
        assert_eq!(plan.kept_local_bytes, 300);
        assert_eq!(plan.rebuildable_bytes, 400);
    }

    #[test]
    fn paths_outside_home_are_blocked() {
        let report = StorageReport {
            entries: vec![entry("outside", "/Applications/Tool.app", 99, MigrationAdvice::CopyCandidate)],
            total_bytes: 99,
            unreadable_entries: 0,
        };
        let plan = build_plan(Path::new("/home/user"), Path::new("/Volumes/DevDisk"), &report);
        assert_eq!(plan.blocked_entries, 1);
        assert!(plan.entries.is_empty());
        assert_eq!(plan.blocked_reasons.len(), 1);
    }

    #[test]
    fn unreadable_sources_are_blocked() {
        let mut item = entry("workspace", "/home/user/workspace", 10, MigrationAdvice::CopyCandidate);
        item.readable = false;
        let report = StorageReport {
            entries: vec![item],
            total_bytes: 10,
            unreadable_entries: 1,
        };
        let plan = build_plan(Path::new("/home/user"), Path::new("/Volumes/DevDisk"), &report);
        assert_eq!(plan.copy_bytes, 0);
        assert_eq!(plan.blocked_entries, 1);
    }

    #[test]
    fn destination_inside_source_is_blocked() {
        let report = StorageReport {
            entries: vec![entry("workspace", "/home/user/workspace", 10, MigrationAdvice::CopyCandidate)],
            total_bytes: 10,
            unreadable_entries: 0,
        };
        let plan = build_plan(Path::new("/home/user"), Path::new("/home/user/workspace/DevDisk"), &report);
        assert_eq!(plan.copy_bytes, 0);
        assert_eq!(plan.blocked_entries, 1);
    }

    #[test]
    fn json_contains_source_destination_and_advice() {
        let report = StorageReport {
            entries: vec![entry("workspace", "/home/user/workspace", 10, MigrationAdvice::CopyCandidate)],
            total_bytes: 10,
            unreadable_entries: 0,
        };
        let plan = build_plan(Path::new("/home/user"), Path::new("/Volumes/DevDisk"), &report);
        let json = render_json(&plan);
        assert!(json.contains("copyBytes"));
        assert!(json.contains("/home/user/workspace"));
        assert!(json.contains("copy candidate"));
        assert!(plan.entries[0].destination.ends_with("workspace"));
    }
}
