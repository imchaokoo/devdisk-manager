use crate::{
    manifest::{Disk, Role},
    output,
};
use anyhow::{ensure, Result};
use std::path::{Path, PathBuf};

fn volume(disk: &Disk) -> Result<PathBuf> {
    ensure!(
        matches!(disk.marker.role, Role::Mac | Role::Windows | Role::Shared),
        "only a dedicated volume can be ejected"
    );
    ensure!(
        disk.root.file_name().is_some_and(|n| n == "DevDisk"),
        "expected a DevDisk folder at the volume root"
    );
    let volume = disk.root.parent().unwrap();
    ensure!(
        !std::env::current_dir()?.canonicalize()?.starts_with(volume),
        "leave this volume in the terminal first"
    );
    ensure!(
        !std::env::current_exe()?.canonicalize()?.starts_with(volume),
        "launch DevDisk Manager from the host"
    );
    Ok(volume.to_owned())
}

pub fn request(disk: &Disk, confirm: Option<&str>) -> Result<()> {
    let lock = disk.lock(true)?;
    if let Some(id) = confirm {
        ensure!(
            id == disk.marker.disk_id,
            "disk ID changed, recheck before ejecting"
        );
        let path = volume(disk)?;
        drop(lock);
        platform_request(&path, &disk.marker.disk_id)?;
        println!("已向系统请求弹出。请等待系统确认整个设备已移除，再拔出硬盘。");
    } else {
        output::json(&serde_json::json!({
            "root":disk.root,
            "disk_id":disk.marker.disk_id,
            "role":disk.marker.role,
            "manager_busy":false,
            "eject_requested":false,
            "note":"仅检查管理器占用。关闭所有分区上的应用、终端、虚拟机和文件，等待系统最终确认。"
        }))?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_request(_mount: &Path, _id: &str) -> Result<()> {
    anyhow::bail!("physical eject is supported on macOS and Windows only")
}

#[cfg(target_os = "macos")]
fn platform_request(mount: &Path, id: &str) -> Result<()> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    ensure!(
        mount.parent() == Some(Path::new("/Volumes")),
        "not a macOS volume root"
    );
    let result = Command::new("/usr/sbin/diskutil")
        .args(["info", "-plist"])
        .arg(mount)
        .output()?;
    ensure!(
        result.status.success(),
        "diskutil could not identify this volume"
    );
    let field = |key: &str| -> Result<String> {
        let mut child = Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child.stdin.take().unwrap().write_all(&result.stdout)?;
        let out = child.wait_with_output()?;
        ensure!(out.status.success(), "missing volume property {key}");
        Ok(String::from_utf8(out.stdout)?.trim_end().to_owned())
    };
    ensure!(
        field("Internal")? == "false" && Path::new(&field("MountPoint")?) == mount,
        "internal or ambiguous disk"
    );
    ensure!(
        Disk::open(&mount.join("DevDisk"))?.marker.disk_id == id,
        "disk changed"
    );
    let status = Command::new("/usr/sbin/diskutil")
        .arg("eject")
        .arg(mount)
        .status()?;
    ensure!(
        status.success(),
        "eject failed or volume in use, do not unplug"
    );
    Ok(())
}

#[cfg(windows)]
fn platform_request(mount: &Path, id: &str) -> Result<()> {
    use anyhow::bail;
    use std::{
        path::{Component, Prefix},
        process::Command,
    };
    let Some(Component::Prefix(p)) = mount.components().next() else {
        bail!("missing drive")
    };
    let (Prefix::VerbatimDisk(letter) | Prefix::Disk(letter)) = p.kind() else {
        bail!("expected a drive letter")
    };
    ensure!(
        mount.parent().is_none() && letter.is_ascii_alphabetic(),
        "expected a volume root"
    );
    let status = Command::new(crate::disk::powershell_path())
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("eject.ps1"),
        ])
        .env("DEVDISK_LETTER", (letter as char).to_string())
        .env("DEVDISK_ID", id)
        .status()?;
    ensure!(status.success(),"Windows did not confirm removal. Check the drive in Safely Remove Hardware before unplugging");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_session_blocks_eject_and_fake_devices_never_eject() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = crate::simulator::create(tmp.path()).unwrap();
        let lease = disk.lock(false).unwrap();
        assert!(request(&disk, None).is_err());
        drop(lease);
        assert!(disk.lock(true).is_ok());
        assert!(request(&disk, Some("wrong-id")).is_err());
        assert!(request(&disk, Some(&disk.marker.disk_id)).is_err());
    }
    #[test]
    fn change_of_media_invalidates_an_old_selection() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = crate::simulator::create(tmp.path()).unwrap();
        let fresh = tempfile::tempdir().unwrap();
        crate::simulator::create(fresh.path()).unwrap();
        let file = crate::manifest::MARKER;
        std::fs::copy(fresh.path().join(file), tmp.path().join(file)).unwrap();
        assert!(disk.lock(false).is_err());
    }
}
