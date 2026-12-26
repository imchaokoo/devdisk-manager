use super::Volume;
use anyhow::Result;

#[cfg(target_os = "macos")]
fn mac_info(mount: &std::path::Path) -> Result<Volume> {
    use anyhow::{ensure, Context};
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let raw = Command::new("/usr/sbin/diskutil")
        .args(["info", "-plist"])
        .arg(mount)
        .output()?;
    ensure!(raw.status.success(), "无法确认挂载位置，请稍后重试");
    let field = |key: &str| -> Result<String> {
        let mut child = Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        child
            .stdin
            .take()
            .context("plutil input")?
            .write_all(&raw.stdout)?;
        let value = child.wait_with_output()?;
        ensure!(value.status.success(), "缺少宗卷信息 {key}");
        Ok(String::from_utf8(value.stdout)?.trim_end().to_owned())
    };
    let label = field("VolumeName")?;
    ensure!(
        mount == std::path::Path::new(&field("MountPoint")?),
        "挂载点已变化，请重新检查"
    );
    Ok(Volume {
        label,
        mount: mount.to_owned(),
        device: field("DeviceIdentifier")?,
        identity: field("VolumeUUID").or_else(|_| field("DiskUUID"))?,
        filesystem: field("FilesystemType").or_else(|_| field("FilesystemName"))?,
        bus: field("BusProtocol").unwrap_or_default(),
        bytes: fs2::total_space(mount)?,
        eligible: field("Internal")? == "false" && field("WritableVolume")? == "true",
    })
}

#[cfg(target_os = "macos")]
pub(super) fn scan() -> Result<Vec<Volume>> {
    use crate::guard;
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/Volumes")? {
        let entry = entry?;
        // macOS may suffix a duplicate mount with a space and number.
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let prefix = name.split(' ').next().unwrap_or_default();
        if !super::known(prefix) {
            continue;
        }
        let path = entry.path();
        guard::directory(&path)?;
        let volume = mac_info(&path)?;
        if super::known(&volume.label) {
            found.push(volume);
        }
    }
    Ok(found)
}

#[cfg(windows)]
pub(super) fn scan() -> Result<Vec<Volume>> {
    use anyhow::ensure;
    let result = std::process::Command::new(crate::disk::powershell_path())
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("volumes.ps1"),
        ])
        .output()?;
    ensure!(result.status.success(), "无法核对 Windows 卷和物理设备");
    Ok(serde_json::from_slice(&result.stdout)?)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn scan() -> Result<Vec<Volume>> {
    anyhow::bail!("首次接盘向导仅支持 macOS 和 Windows，请使用 simulate 演练")
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn mac_native_info_reads_plist_without_writing_to_the_boot_volume() {
    let root = std::path::Path::new("/");
    let info = mac_info(root).unwrap();
    assert_eq!(info.mount, root);
    assert!(!info.identity.is_empty());
    assert!(info.filesystem.eq_ignore_ascii_case("apfs"));
}
