use crate::device::DeviceInfo;
use crate::disk::DiskCandidate;
use crate::scanner::SoftwareInfo;

pub fn print_report(device: &DeviceInfo, software: &[SoftwareInfo], disks: &[DiskCandidate]) {
    println!("\n=== DevDisk Manager ===");
    println!("OS: {} ({})", device.os, device.os_version);
    println!("Architecture: {}", device.architecture);
    println!("Hostname: {}", device.hostname);
    println!("\n[Development tools]");
    for item in software {
        println!(
            "{:<16} {:<18} {:<10} {}",
            item.name,
            item.category,
            if item.installed { "found" } else { "not found" },
            item.version.as_deref().unwrap_or(&item.executable)
        );
    }
    println!("\n[DevDisk candidates]");
    for disk in disks {
        println!(
            "{} mounted={} manifest={} path={}",
            disk.name,
            disk.mounted,
            disk.has_manifest,
            disk.path.display()
        );
    }
}
