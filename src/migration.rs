use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct CopyReport {
    pub files: u64,
    pub bytes: u64,
    pub destination: PathBuf,
}

/// Copy-only operation. Never deletes or modifies the source.
pub fn copy_tree_verified(source: &Path, destination: &Path) -> io::Result<CopyReport> {
    if !source.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "source must be a directory",
        ));
    }
    if source == destination || destination.starts_with(source) || source.starts_with(destination) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "source and destination must not overlap",
        ));
    }
    if destination.exists()
        && (!destination.is_dir() || fs::read_dir(destination)?.next().is_some())
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination must be absent or empty",
        ));
    }
    fs::create_dir_all(destination)?;
    let mut report = CopyReport {
        files: 0,
        bytes: 0,
        destination: destination.to_path_buf(),
    };
    copy_dir(source, destination, &mut report)?;
    Ok(report)
}

fn copy_dir(source: &Path, destination: &Path, report: &mut CopyReport) -> io::Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        let kind = fs::symlink_metadata(&from)?.file_type();
        if kind.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("refusing symlink: {}", from.display()),
            ));
        } else if kind.is_dir() {
            fs::create_dir_all(&to)?;
            copy_dir(&from, &to, report)?;
        } else if kind.is_file() {
            copy_file(&from, &to)?;
            report.files += 1;
            report.bytes += fs::metadata(&from)?.len();
        }
    }
    Ok(())
}

fn checksum(path: &Path) -> io::Result<u64> {
    let mut file = fs::File::open(path)?;
    let mut hash = 0xcbf29ce484222325u64;
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        for byte in &buffer[..n] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    Ok(hash)
}
fn copy_file(source: &Path, destination: &Path) -> io::Result<()> {
    let mut input = fs::File::open(source)?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    if checksum(source)? != checksum(destination)? {
        let _ = fs::remove_file(destination);
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "checksum verification failed",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copies_and_verifies_without_deleting_source() {
        let base = std::env::temp_dir().join(format!("devdisk-copy-{}", std::process::id()));
        let src = base.join("src");
        let dst = base.join("dst");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("nested/a.txt"), b"devdisk").unwrap();
        let report = copy_tree_verified(&src, &dst).unwrap();
        assert_eq!(report.files, 1);
        assert_eq!(fs::read(dst.join("nested/a.txt")).unwrap(), b"devdisk");
        assert!(src.join("nested/a.txt").exists());
        let _ = fs::remove_dir_all(base);
    }
    #[test]
    fn refuses_non_empty_destination() {
        let base =
            std::env::temp_dir().join(format!("devdisk-copy-existing-{}", std::process::id()));
        let src = base.join("src");
        let dst = base.join("dst");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("keep"), b"keep").unwrap();
        assert_eq!(
            copy_tree_verified(&src, &dst).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let _ = fs::remove_dir_all(base);
    }
}
