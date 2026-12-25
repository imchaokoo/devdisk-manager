use std::path::PathBuf;

#[derive(Debug)]
pub struct DiskCandidate {
    pub name: String,
    pub path: PathBuf,
    pub mounted: bool,
    pub has_manifest: bool,
}

#[cfg(target_os = "macos")]
pub fn detect_candidates() -> Vec<DiskCandidate> {
    ["DevMac", "DevWin", "Shared"]
        .iter()
        .map(|name| candidate(name, PathBuf::from(format!("/Volumes/{name}"))))
        .collect()
}

#[cfg(target_os = "windows")]
pub fn detect_candidates() -> Vec<DiskCandidate> {
    ('D'..='Z')
        .map(|letter| PathBuf::from(format!("{letter}:\\")))
        .filter(|path| path.exists())
        .map(|path| candidate("drive", path))
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn detect_candidates() -> Vec<DiskCandidate> {
    Vec::new()
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn candidate(name: &str, path: PathBuf) -> DiskCandidate {
    let mounted = path.is_dir();
    let has_manifest = mounted && crate::manifest::DiskLayout::at(&path).is_valid();

    DiskCandidate {
        name: name.to_string(),
        path,
        mounted,
        has_manifest,
    }
}
