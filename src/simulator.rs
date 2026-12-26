use crate::manifest::{Disk, Role};
use anyhow::Result;
use std::path::Path;

pub fn create(root: &Path) -> Result<Disk> {
    Disk::init(root, Role::Simulation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::MARKER;
    use std::fs;
    #[test]
    fn simulation_is_valid_and_stable() {
        let tmp = tempfile::tempdir().unwrap();
        let d = create(tmp.path()).unwrap();
        assert_eq!(d.marker, create(tmp.path()).unwrap().marker);
        for profile in ["mac-arm64", "mac-x64", "windows-x64"] {
            assert_eq!(
                Disk::discover(&d.profile(profile).unwrap()).unwrap().marker,
                d.marker
            );
        }
        assert!(Disk::init(tmp.path(), Role::Combined).is_err());
    }
    #[test]
    fn malformed_or_foreign_marker_is_preserved() {
        let tmp = tempfile::tempdir().unwrap();
        create(tmp.path()).unwrap();
        let path = tmp.path().join(MARKER);
        for invalid in [
            r#"{"schemaVersion": 10, "product":"DevDisk Manager"}"#,
            "other",
        ] {
            fs::write(&path, invalid).unwrap();
            assert!(create(tmp.path()).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        }
    }
    #[test]
    fn shared_cannot_activate() {
        let tmp = tempfile::tempdir().unwrap();
        let d = Disk::init(tmp.path(), Role::Shared).unwrap();
        assert!(d.profile("mac-arm64").is_err());
        assert!(!tmp.path().join("DevWin").exists());
    }
    #[test]
    fn refuses_unrelated_nonempty_target() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("mine"), b"data").unwrap();
        assert!(create(temp.path()).is_err());
        assert!(!temp.path().join(MARKER).exists());
    }
}
