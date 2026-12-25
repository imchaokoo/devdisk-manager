use std::fs;
use std::io;
use std::path::PathBuf;

pub struct Simulator {
    pub root: PathBuf,
}

impl Simulator {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
    pub fn initialize(&self) -> io::Result<()> {
        for directory in ["DevMac", "DevWin", "Shared", "Manifests"] {
            fs::create_dir_all(self.root.join(directory))?;
        }
        Ok(())
    }
    pub fn write_manifest(&self) -> io::Result<()> {
        let manifest = r#"{
  "schemaVersion": 1,
  "product": "DevDisk",
  "mode": "SIMULATION"
}
"#;
        fs::write(self.root.join("devdisk.json"), manifest)
    }
    pub fn is_valid(&self) -> bool {
        self.root.join("devdisk.json").is_file()
            && ["DevMac", "DevWin", "Shared", "Manifests"]
                .iter()
                .all(|name| self.root.join(name).is_dir())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn temp_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("devdisk-manager-test-{nonce}"))
    }
    #[test]
    fn creates_valid_layout() {
        let root = temp_root();
        let simulator = Simulator::new(root.clone());
        simulator.initialize().unwrap();
        simulator.write_manifest().unwrap();
        assert!(simulator.is_valid());
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn rejects_missing_manifest() {
        let root = temp_root();
        let simulator = Simulator::new(root.clone());
        simulator.initialize().unwrap();
        assert!(!simulator.is_valid());
        let _ = fs::remove_dir_all(root);
    }
}
