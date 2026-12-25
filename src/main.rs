mod device;
mod disk;
mod output;
mod scanner;
mod simulator;

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "doctor".to_string());

    let result: Result<(), String> = match command.as_str() {
        "doctor" => {
            let host = device::detect();
            let tools = scanner::scan();
            let disks = disk::detect_candidates();
            output::print_report(&host, &tools, &disks);
            Ok(())
        }
        "scan" => {
            for tool in scanner::scan() {
                println!("{:<12} {:<10} {}", tool.name,
                    if tool.installed { "found" } else { "not found" }, tool.executable);
            }
            Ok(())
        }
        "simulate" => (|| -> Result<(), String> {
            let mut root = PathBuf::from("./simulator");
            while let Some(arg) = args.next() {
                if arg == "--root" {
                    if let Some(value) = args.next() { root = PathBuf::from(value); }
                }
            }
            let simulator = simulator::Simulator::new(root);
            simulator.initialize().map_err(|e| format!("initialize failed: {e}"))?;
            simulator.write_manifest().map_err(|e| format!("manifest write failed: {e}"))?;
            println!("Simulator: {}", simulator.root.display());
            println!("Valid layout: {}", simulator.is_valid());
            Ok(())
        })(),
        "help" | "--help" | "-h" => {
            println!("DevDisk Manager 0.1.0");
            println!("  doctor                 Inspect host and disk candidates");
            println!("  scan                   Scan selected tools on PATH");
            println!("  simulate [--root PATH] Create a local simulator layout");
            Ok(())
        }
        other => Err(format!("unknown command: {other}. Run 'devdisk-manager help'.")),
    };

    if let Err(error) = result { eprintln!("error: {error}"); std::process::exit(1); }
}
