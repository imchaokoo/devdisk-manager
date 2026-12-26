use crate::{
    scanner::SoftwareInfo,
    storage_scan::{format_bytes, Report},
};
use anyhow::Result;
use serde::Serialize;
pub fn json(report: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(report)?);
    Ok(())
}
pub fn tools(items: &[SoftwareInfo]) {
    for item in items {
        println!(
            "{:<20} {:<20} {:<20} {}",
            item.name,
            item.category,
            item.version
                .as_deref()
                .unwrap_or(if item.installed { "found" } else { "-" }),
            item.executable
        );
    }
}
pub fn storage(report: &Report) {
    for item in &report.entries {
        println!(
            "{:>12}  {:<25} {:<20} {:?} {}  {}",
            format_bytes(item.bytes),
            item.name,
            item.category,
            item.advice,
            item.path.display(),
            if item.skipped > 0 { "[partial]" } else { "" }
        );
    }
    println!(
        "{} selected paths, {} total, {} to review for copying, {} incomplete.",
        report.entries.len(),
        format_bytes(report.total_bytes),
        format_bytes(report.candidate_bytes),
        report.partial_entries
    );
    if report.estimated {
        println!("Approximate du sizes only. Review live files before copying.")
    }
}
