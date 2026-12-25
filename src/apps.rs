//! Mac app bundles require resource forks, permissions and internal framework links.
use crate::{guard, manifest::Disk, output, session::Environment};
use anyhow::{ensure, Context, Result};
use std::{fs, path::Path, process::Command};

pub fn supported(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            matches!(
                name,
                "IntelliJ IDEA.app"
                    | "IntelliJ IDEA CE.app"
                    | "DataGrip.app"
                    | "Visual Studio Code.app"
                    | "Navicat Premium.app"
                    | "Zed.app"
                    | "Android Studio.app"
            )
        })
}

fn inspect(bundle: &Path) -> Result<(u64, u64)> {
    let mut bytes = 0u64;
    let mut files = 0u64;
    for item in walkdir::WalkDir::new(bundle).follow_root_links(false) {
        let item = item?;
        let meta = fs::symlink_metadata(item.path())?;
        if guard::linked(&meta) {
            let link = fs::read_link(item.path())?;
            ensure!(
                !link.is_absolute() && item.path().canonicalize()?.starts_with(bundle),
                "external bundle link"
            );
        } else if meta.is_file() {
            bytes = bytes.checked_add(meta.len()).context("bundle too large")?;
            files += 1;
        } else {
            ensure!(meta.is_dir(), "unsupported app component")
        }
    }
    Ok((files, bytes))
}
fn signature(path: &Path) -> Result<()> {
    let ok = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(path)
        .status()?;
    ensure!(ok.success(), "app signature check failed");
    Ok(())
}

pub fn import(disk: &Disk, source: &Path, confirm: bool) -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "app import handles macOS bundles only"
    );
    let _lease = disk.lock(false)?;
    let src = guard::directory(source)?;
    let user_apps = crate::storage_scan::home()?.join("Applications");
    ensure!(
        supported(&src)
            && (src.parent() == Some(Path::new("/Applications"))
                || src.parent() == Some(&user_apps)),
        "select a supported IDE in Applications"
    );
    let apps = Environment::read(disk, None)?.directory.join("Apps");
    let dest = apps.join(src.file_name().unwrap());
    guard::absent(&dest)?;
    signature(&src)?;
    let (files, bytes) = inspect(&src)?;
    let available = fs2::available_space(&apps)?;
    ensure!(
        available >= bytes.saturating_add(64 << 20),
        "insufficient space"
    );
    output::json(
        &serde_json::json!({"source":src,"destination":dest,"bytes":bytes,"files":files,"available":available,"confirmed":confirm}),
    )?;
    if !confirm {
        return Ok(());
    }
    // Stage on the destination volume and verify the signature before publication.
    let staging = tempfile::Builder::new()
        .prefix(".devdisk-app-")
        .tempdir_in(&apps)?;
    let copy = staging.path().join(src.file_name().unwrap());
    let status = Command::new("/usr/bin/ditto")
        .args(["--rsrc", "--extattr"])
        .arg(&src)
        .arg(&copy)
        .status()?;
    ensure!(status.success(), "ditto failed, source preserved");
    signature(&copy)?;
    ensure!(
        inspect(&copy)? == (files, bytes),
        "copied bundle does not match source"
    );
    guard::absent(&dest)?;
    fs::rename(copy, &dest)?;
    println!("已复制并通过签名检查。请从新位置试运行，原应用保留。");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_app_import_to_known_tools() {
        assert!(supported(Path::new("IntelliJ IDEA.app")));
        assert!(!supported(Path::new("Docker.app")));
        assert!(!supported(Path::new("Xcode.app")));
    }
    #[cfg(unix)]
    #[test]
    fn framework_links_must_resolve_inside_the_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = tmp.path().canonicalize().unwrap();
        fs::write(bundle.join("sdk"), b"demo").unwrap();
        std::os::unix::fs::symlink("sdk", bundle.join("alias")).unwrap();
        assert_eq!(inspect(&bundle).unwrap(), (1, 4));
        std::os::unix::fs::symlink("..", bundle.join("escape")).unwrap();
        assert!(inspect(&bundle).is_err());
    }
}
