mod app_scan;
mod device;
mod disk;
mod manifest;
mod migration;
mod migration_plan;
mod output;
mod scanner;
mod simulator;
mod storage_scan;

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "doctor".to_string());
    let result: Result<(), String> = match command.as_str() {
        "doctor" => {
            output::print_report(&device::detect(), &scanner::scan(), &disk::detect_candidates());
            Ok(())
        }
        "scan-apps" => {
            let apps = app_scan::scan_macos_applications();
            println!("\\n=== macOS application bundles (sorted by size) ===");
            for app in &apps {
                println!("{:<34} {:>10} {:>9}  {}{}",
                    app.name, app_scan::format_bytes(app.bytes), format!("{} files", app.files),
                    app.path.display(), if app.readable { "" } else { " [PARTIAL]" });
            }
            println!("\\nApplications found: {}", apps.len());
            Ok(())
        }
        "plan" => {
            let values: Vec<String> = args.collect();
            let disk_root = values.iter().find(|value| !value.starts_with("--"))
                .map(PathBuf::from).unwrap_or_else(|| PathBuf::from("./DevDisk"));
            let home = std::env::var_os("HOME").map(PathBuf::from)
                .ok_or_else(|| "HOME environment variable is not set".to_string());
            match home {
                Ok(home) => {
                    let report = storage_scan::scan_home_at(&home);
                    let plan = migration_plan::build_plan(&home, &disk_root, &report);
                    if values.iter().any(|value| value == "--json") {
                        print!("{}", migration_plan::render_json(&plan));
                    } else {
                        print!("{}", migration_plan::render_text(&plan));
                    }
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        "scan-storage" => {
            let report = storage_scan::scan_home();
            if args.any(|arg| arg == "--json") {
                print!("{}", storage_scan::json_report(&report));
                return;
            }
            println!("\n=== Storage inventory (home + macOS Applications) ===");
            for entry in &report.entries {
                println!("{:<26} {:>10} {:>8}  {:<22} {}{}",
                    entry.name,
                    storage_scan::format_bytes(entry.bytes),
                    format!("{} files", entry.files),
                    entry.kind.label(),
                    entry.advice.label(),
                    if entry.readable { "" } else { " [PARTIAL: permission/read error]" });
            }
            println!("\nScanned total: {}", storage_scan::format_bytes(report.total_bytes));
            println!("Entries with read errors: {}", report.unreadable_entries);
            println!("Note: this is a non-overlapping inventory of selected paths, not the full disk usage.");
            Ok(())
        }
        "scan" => {
            for item in scanner::scan() {
                println!("{:<16} {:<18} {:<10} {}", item.name, item.category,
                    if item.installed { "found" } else { "not found" },
                    item.version.as_deref().unwrap_or(&item.executable));
            }
            Ok(())
        }
        "init" => (|| -> Result<(), String> {
            let root = args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("./DevDisk"));
            manifest::DiskLayout::at(&root).initialize().map_err(|e| e.to_string())?;
            println!("Initialized DevDisk layout at {}", root.display());
            Ok(())
        })(),
        "validate" => (|| -> Result<(), String> {
            let root = args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            let layout = manifest::DiskLayout::discover(&root).unwrap_or_else(|| manifest::DiskLayout::at(root));
            let issues = layout.validate().map_err(|e| e.to_string())?;
            if layout.is_valid() { println!("DevDisk layout is valid"); }
            else { for issue in issues { println!("INVALID: {issue}"); } return Err("layout validation failed".into()); }
            Ok(())
        })(),
        "copy" => (|| -> Result<(), String> {
            let source = args.next().ok_or("usage: devdisk-manager copy <source> <destination>")?;
            let destination = args.next().ok_or("usage: devdisk-manager copy <source> <destination>")?;
            println!("Copy-only operation: source files will not be deleted or changed.");
            let report = migration::copy_tree_verified(&PathBuf::from(source), &PathBuf::from(destination))
                .map_err(|e| format!("copy failed: {e}"))?;
            println!("Copied {} files / {} bytes to {}", report.files, report.bytes, report.destination.display());
            Ok(())
        })(),
        "simulate" => (|| -> Result<(), String> {
            let mut root = PathBuf::from("./simulator");
            while let Some(arg) = args.next() { if arg == "--root" { if let Some(value) = args.next() { root = PathBuf::from(value); } } }
            let simulator = simulator::Simulator::new(root.clone());
            simulator.initialize().map_err(|e| format!("initialize failed: {e}"))?;
            simulator.write_manifest().map_err(|e| format!("manifest write failed: {e}"))?;
            println!("Simulator: {}", root.display());
            println!("Valid layout: {}", simulator.is_valid());
            Ok(())
        })(),
        "help" | "--help" | "-h" => {
            println!("DevDisk Manager");
            println!("  doctor                         Inspect host, tools and disks");
            println!("  scan                           Scan development tools and versions");
            println!("  scan-storage [--json]          Inventory selected home folders and storage usage");
            println!("  plan [DISK_ROOT] [--json]      Build a read-only migration plan and space estimate");
            println!("  scan-apps                      Scan individual macOS .app bundle sizes");
            println!("  init [PATH]                    Initialize a DevDisk layout");
            println!("  validate [PATH]                Validate a DevDisk layout");
            println!("  copy <SOURCE> <DESTINATION>    Copy and verify; source is preserved");
            println!("  simulate [--root PATH]         Create a simulator layout");
            Ok(())
        }
        other => Err(format!("unknown command: {other}. Run 'devdisk-manager help'.")),
    };
    if let Err(error) = result { eprintln!("error: {error}"); std::process::exit(1); }
}
