use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "devdisk.json";
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskLayout {
    pub root: PathBuf,
    pub dev_mac: PathBuf,
    pub dev_win: PathBuf,
    pub shared: PathBuf,
    pub manifests: PathBuf,
}
impl DiskLayout {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            dev_mac: root.join("DevMac"),
            dev_win: root.join("DevWin"),
            shared: root.join("Shared"),
            manifests: root.join("Manifests"),
            root,
        }
    }
    pub fn initialize(&self) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        for path in [&self.dev_mac, &self.dev_win, &self.shared, &self.manifests] {
            fs::create_dir_all(path)?;
        }
        let manifest = self.root.join(MANIFEST_FILE);
        if !manifest.exists() {
            let id = format!(
                "devdisk-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            );
            let body = format!("{{\n  \"schemaVersion\": {SCHEMA_VERSION},\n  \"product\": \"DevDisk Manager\",\n  \"diskId\": \"{id}\",\n  \"layout\": {{ \"mac\": \"DevMac\", \"windows\": \"DevWin\", \"shared\": \"Shared\", \"manifests\": \"Manifests\" }}\n}}\n");
            fs::write(manifest, body)?;
        }
        Ok(())
    }
    pub fn validate(&self) -> io::Result<Vec<String>> {
        let mut issues = Vec::new();
        let path = self.root.join(MANIFEST_FILE);
        if !path.is_file() {
            issues.push(format!("missing {MANIFEST_FILE}"));
        } else {
            let body = fs::read_to_string(path)?;
            if !body.contains("\"schemaVersion\": 1") {
                issues.push("unsupported schema version".into());
            }
            if !body.contains("\"DevDisk Manager\"") {
                issues.push("invalid product marker".into());
            }
        }
        for (name, path) in [
            ("DevMac", &self.dev_mac),
            ("DevWin", &self.dev_win),
            ("Shared", &self.shared),
            ("Manifests", &self.manifests),
        ] {
            if !path.is_dir() {
                issues.push(format!("missing directory {name}"));
            }
        }
        Ok(issues)
    }
    pub fn is_valid(&self) -> bool {
        self.validate().map(|v| v.is_empty()).unwrap_or(false)
    }
    pub fn discover(start: &Path) -> Option<Self> {
        let mut current = Some(start);
        while let Some(path) = current {
            let layout = Self::at(path);
            if layout.root.join(MANIFEST_FILE).is_file() {
                return layout.is_valid().then_some(layout);
            }
            current = path.parent();
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initializes_and_validates() {
        let root = std::env::temp_dir().join(format!("devdisk-layout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let layout = DiskLayout::at(&root);
        layout.initialize().unwrap();
        assert!(layout.is_valid());
        let _ = fs::remove_dir_all(root);
    }
}
