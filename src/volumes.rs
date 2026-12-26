//! Read-only first-connect diagnostics. Volume labels are hints, never authority
//! for modifying a filesystem or choosing an eject target.
use crate::{
    manifest::{Disk, Role, MARKER},
    output,
};
use anyhow::Result;
use serde_json::{json, Value};
use std::path::Path;

fn state(mount: Option<&Path>, role: Role) -> &'static str {
    let Some(mount) = mount else {
        return "未提供挂载点，请在系统中检查宗卷";
    };
    if !mount.is_absolute() || !mount.is_dir() {
        return "挂载点不可访问";
    }
    let root = mount.join("DevDisk");
    match root.join(MARKER).try_exists() {
        Ok(false) if !root.exists() => "已挂载，尚未创建 DevDisk 目录",
        Ok(false) => "已有 DevDisk 路径，未找到标记，请检查已有内容",
        Err(_) => "无法读取开发盘标记",
        Ok(true) => match Disk::open(&root) {
            Ok(disk) if disk.marker.role == role => "已挂载，标记匹配",
            Ok(_) => "已挂载，卷名与标记用途不一致",
            Err(_) => "已挂载，标记或目录异常",
        },
    }
}

fn summarize(items: &[Value]) -> Value {
    let mut reports = Vec::new();
    for (label, role) in [
        ("DevMac", Role::Mac),
        ("DevWin", Role::Windows),
        ("Shared", Role::Shared),
    ] {
        let matches: Vec<_> = items
            .iter()
            .filter(|item| {
                item["label"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(label))
            })
            .collect();
        if matches.is_empty() {
            reports.push(
                json!({"label":label,"status":"未找到此卷名，可能未识别、已改名或不支持该格式"}),
            );
            continue;
        }
        for item in &matches {
            let mount = item["mount"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(Path::new);
            let status = if matches.len() > 1 {
                "有重名卷，请先在系统中确认物理设备"
            } else {
                state(mount, role)
            };
            reports.push(json!({
                "label":label,"mount":mount,"device":item["device"],"bytes":item["bytes"],
                "type":item["type"],"status":status
            }));
        }
    }
    json!({
        "volumes":reports,
        "note":"仅核对卷名和标记。卷名不能证明属于同一硬盘。Mac 上的 Microsoft Basic Data 不能区分 NTFS 和 ExFAT。"
    })
}

#[cfg(any(target_os = "macos", test))]
fn mac_volumes(tree: &Value) -> Result<Vec<Value>> {
    use anyhow::Context;
    let disks = tree["AllDisksAndPartitions"]
        .as_array()
        .context("缺少分区表信息")?;
    let mut volumes = Vec::new();
    for disk in disks {
        for key in ["Partitions", "APFSVolumes"] {
            if let Some(parts) = disk[key].as_array() {
                for part in parts {
                    if part["VolumeName"].is_string() {
                        volumes.push(json!({
                            "label":part["VolumeName"],"mount":part["MountPoint"],
                            "device":part["DeviceIdentifier"],"bytes":part["Size"],"type":part["Content"]
                        }));
                    }
                }
            }
        }
    }
    Ok(volumes)
}

#[cfg(target_os = "macos")]
fn inspect() -> Result<Vec<Value>> {
    use anyhow::ensure;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let list = Command::new("/usr/sbin/diskutil")
        .args(["list", "-plist", "external"])
        .output()?;
    ensure!(list.status.success(), "无法读取外置磁盘列表");
    let mut converter = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    converter.stdin.take().unwrap().write_all(&list.stdout)?;
    let parsed = converter.wait_with_output()?;
    ensure!(parsed.status.success(), "无法解析外置磁盘信息");
    mac_volumes(&serde_json::from_slice(&parsed.stdout)?)
}

#[cfg(windows)]
fn inspect() -> Result<Vec<Value>> {
    use anyhow::ensure;
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$items = @(Get-Volume | Where-Object { $_.FileSystemLabel -in 'DevMac','DevWin','Shared' } | ForEach-Object {
    $mount = if ([string]$_.DriveLetter -match '^[A-Za-z]$') { "$($_.DriveLetter):\" } else { $null }
    [PSCustomObject]@{ label=$_.FileSystemLabel; mount=$mount; device=$_.DriveLetter; bytes=$_.Size; type=$_.FileSystem }
})
ConvertTo-Json -InputObject $items -Compress
"#;
    let result = std::process::Command::new(crate::disk::powershell_path())
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])
        .output()?;
    ensure!(result.status.success(), "无法读取 Windows 卷信息");
    Ok(serde_json::from_slice(&result.stdout)?)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn inspect() -> Result<Vec<Value>> {
    anyhow::bail!("仅支持 macOS 和 Windows 读取系统卷列表")
}

pub fn run() -> Result<()> {
    output::json(&summarize(&inspect()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_missing_unmounted_and_uninitialized_volumes() {
        let tmp = tempfile::tempdir().unwrap();
        let fixture = json!({"AllDisksAndPartitions":[
            {"Partitions":[{"VolumeName":"SHARED","DeviceIdentifier":"disk8s3"}]},
            {"APFSVolumes":[{"VolumeName":"DevMac","MountPoint":tmp.path()}]}
        ]});
        let volumes = mac_volumes(&fixture).unwrap();
        let report = summarize(&volumes);
        assert!(report["volumes"][0]["status"]
            .as_str()
            .unwrap()
            .contains("尚未创建"));
        assert!(report["volumes"][1]["status"]
            .as_str()
            .unwrap()
            .contains("未找到此卷名"));
        assert!(report["volumes"][2]["status"]
            .as_str()
            .unwrap()
            .contains("未提供挂载点"));
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
        Disk::init(&tmp.path().join("DevDisk"), Role::Mac).unwrap();
        assert_eq!(
            summarize(&volumes)["volumes"][0]["status"],
            "已挂载，标记匹配"
        );
        let both = [volumes.clone(), volumes].concat();
        assert!(summarize(&both)["volumes"][0]["status"]
            .as_str()
            .unwrap()
            .contains("重名"));
    }
}
