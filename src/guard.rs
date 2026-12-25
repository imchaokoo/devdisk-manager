use anyhow::{bail, ensure, Context, Result};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

pub fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

// Check each component below an already selected root, including the leaf.
pub fn checked(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            bail!("expected a relative path")
        };
        path.push(name);
        let m =
            fs::symlink_metadata(&path).with_context(|| format!("inspect {}", path.display()))?;
        ensure!(!linked(&m), "link or reparse point: {}", path.display());
    }
    Ok(path)
}

pub fn directory(path: &Path) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        !linked(&meta) && meta.is_dir(),
        "expected real directory: {}",
        path.display()
    );
    Ok(path.canonicalize()?)
}

pub fn absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => bail!("destination already exists: {}", path.display()),
    }
}

pub fn small_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let m = fs::symlink_metadata(path)?;
    ensure!(
        !linked(&m) && m.is_file() && m.len() <= limit,
        "invalid or oversized file: {}",
        path.display()
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "oversized input");
    Ok(bytes)
}

pub fn new_file(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.create_new(true).write(true).open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}
