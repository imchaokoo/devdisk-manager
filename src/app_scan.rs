use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppBundle {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub readable: bool,
}

pub fn scan_macos_applications() -> Vec<AppBundle> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
    }
    scan_app_roots(&roots)
}

fn scan_app_roots(roots: &[PathBuf]) -> Vec<AppBundle> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|v| v.to_str()) != Some("app") {
                continue;
            }
            let metadata = match fs::symlink_metadata(&path) {
                Ok(value) if value.is_dir() && !value.file_type().is_symlink() => value,
                _ => continue,
            };
            let _ = metadata;
            let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen.insert(canonical) {
                continue;
            }
            let (bytes, files, readable) = directory_size(&path);
            let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("Unknown.app")
                .trim_end_matches(".app").to_string();
            apps.push(AppBundle { name, path, bytes, files, readable });
        }
    }
    apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    apps
}

fn directory_size(root: &Path) -> (u64, u64, bool) {
    let metadata = match fs::symlink_metadata(root) {
        Ok(value) => value,
        Err(_) => return (0, 0, false),
    };
    if metadata.file_type().is_symlink() { return (0, 0, true); }
    if metadata.is_file() { return (metadata.len(), 1, true); }
    if !metadata.is_dir() { return (0, 0, true); }

    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut readable = true;
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return (0, 0, false),
    };
    for entry in entries {
        match entry {
            Ok(entry) => {
                let (child_bytes, child_files, child_readable) = directory_size(&entry.path());
                bytes = bytes.saturating_add(child_bytes);
                files = files.saturating_add(child_files);
                readable &= child_readable;
            }
            Err(_) => readable = false,
        }
    }
    (bytes, files, readable)
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        env::temp_dir().join(format!("devdisk-app-scan-{id}"))
    }

    #[test]
    fn scans_app_bundles_and_sorts_by_size() {
        let root = temp_dir();
        fs::create_dir_all(root.join("Small.app/Contents")).unwrap();
        fs::create_dir_all(root.join("Large.app/Contents")).unwrap();
        fs::write(root.join("Small.app/Contents/a"), [1u8; 2]).unwrap();
        fs::write(root.join("Large.app/Contents/a"), [1u8; 8]).unwrap();
        let apps = scan_app_roots(std::slice::from_ref(&root));
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Large");
        assert_eq!(apps[0].bytes, 8);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn ignores_symlinked_app_bundles() {
        let root = temp_dir();
        fs::create_dir_all(root.join("Real.app")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("Real.app"), root.join("Alias.app")).unwrap();
        let apps = scan_app_roots(std::slice::from_ref(&root));
        assert_eq!(apps.len(), 1);
        let _ = fs::remove_dir_all(root);
    }
}
