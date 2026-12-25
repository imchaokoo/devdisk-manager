use std::path::PathBuf;

#[derive(Debug)]
pub struct DiskCandidate { pub name: String, pub path: PathBuf, pub mounted: bool, pub has_manifest: bool }

pub fn detect_candidates() -> Vec<DiskCandidate> {
    #[allow(unused_mut)]
    let mut candidates = Vec::new();
    #[cfg(target_os = "macos")]
    for name in ["DevMac","DevWin","Shared"] {
        candidates.push(candidate(name, PathBuf::from(format!("/Volumes/{name}"))));
    }
    #[cfg(target_os = "windows")]
    for letter in 'D'..='Z' {
        let path = PathBuf::from(format!("{letter}:\\"));
        if path.exists() { candidates.push(candidate("drive", path)); }
    }
    candidates
}

fn candidate(name: &str, path: PathBuf) -> DiskCandidate {
    let mounted = path.is_dir();
    let has_manifest = mounted && path.join("devdisk.json").is_file();
    DiskCandidate { name: name.to_string(), path, mounted, has_manifest }
}
