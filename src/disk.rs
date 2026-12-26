use crate::manifest::{Disk, Role};
use std::path::{Path, PathBuf};

fn volumes() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::fs::read_dir("/Volumes")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect()
    }
    #[cfg(windows)]
    {
        ('D'..='Z')
            .map(|letter| PathBuf::from(format!("{letter}:\\")))
            .collect()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Vec::new()
    }
}

pub fn candidates(explicit: Option<&Path>) -> Vec<Disk> {
    if let Some(path) = explicit {
        return Disk::open(path).into_iter().collect();
    }
    volumes()
        .into_iter()
        .flat_map(|v| [v.join("DevDisk"), v])
        .filter_map(|path| Disk::open(&path).ok())
        .filter(|disk| disk.marker.role != Role::Simulation)
        .collect()
}

pub fn powershell_path() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join("System32/WindowsPowerShell/v1.0/powershell.exe")
}
