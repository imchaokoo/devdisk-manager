//! First connection. Discover only mounted candidates, then bind confirmation
//! to one live volume and the exact proposed directory changes.
mod native;

use crate::{
    guard,
    manifest::{Disk, InitPlan, Role},
    menu, output,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Volume {
    label: String,
    mount: PathBuf,
    device: String,
    identity: String,
    filesystem: String,
    bus: String,
    bytes: u64,
    eligible: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Proposal {
    label: String,
    device: String,
    bus: String,
    filesystem: String,
    bytes: u64,
    root: PathBuf,
    plan: InitPlan,
    confirmation: String,
}

#[derive(Debug, Serialize)]
struct Blocked {
    label: String,
    mount: PathBuf,
    reason: String,
}

#[derive(Debug, Default, Serialize)]
struct Scan {
    ready: Vec<Proposal>,
    blocked: Vec<Blocked>,
}

fn known(label: &str) -> bool {
    ["DevMac", "DevWin", "Shared"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(label))
}

fn role(volume: &Volume, windows: bool) -> Result<Role> {
    let label = &volume.label;
    let fs = &volume.filesystem;
    if label.eq_ignore_ascii_case("Shared") {
        ensure!(fs.eq_ignore_ascii_case("exfat"), "共享卷应使用 ExFAT");
        return Ok(Role::Shared);
    }
    if windows && label.eq_ignore_ascii_case("DevWin") {
        ensure!(
            fs.eq_ignore_ascii_case("ntfs"),
            "DevWin 尚未使用 NTFS。请在 Windows 核对空卷并单独处理，向导不会格式化"
        );
        return Ok(Role::Windows);
    }
    if !windows && label.eq_ignore_ascii_case("DevMac") {
        ensure!(fs.eq_ignore_ascii_case("apfs"), "DevMac 应使用 APFS");
        return Ok(Role::Mac);
    }
    bail!("该开发卷留给另一系统处理")
}

fn plan(volume: &Volume, all: &[Volume], windows: bool) -> Result<Proposal> {
    ensure!(
        all.iter()
            .filter(|v| v.label.eq_ignore_ascii_case(&volume.label))
            .count()
            == 1,
        "有重名卷，请先确认设备"
    );
    let role = role(volume, windows)?;
    ensure!(
        volume.eligible && volume.bytes > 0 && !volume.identity.trim().is_empty(),
        "系统盘、只读盘或无法确认的卷，已跳过"
    );
    ensure!(volume.mount.is_absolute(), "无效的卷根路径");
    guard::directory(&volume.mount)?;
    let root = volume.mount.join("DevDisk");
    let plan = Disk::plan_init(&root, role)?;
    let digest = Sha256::digest(serde_json::to_vec(&(volume, &plan))?);
    Ok(Proposal {
        label: volume.label.clone(),
        device: volume.device.clone(),
        bus: volume.bus.clone(),
        filesystem: volume.filesystem.clone(),
        bytes: volume.bytes,
        root,
        plan,
        confirmation: format!("{digest:x}"),
    })
}

fn inspect(volumes: &[Volume], windows: bool) -> Scan {
    let mut scan = Scan::default();
    for volume in volumes.iter().filter(|v| known(&v.label)) {
        match plan(volume, volumes, windows) {
            Ok(entry) => scan.ready.push(entry),
            Err(e) => scan.blocked.push(Blocked {
                label: volume.label.clone(),
                mount: volume.mount.clone(),
                reason: format!("{e:#}"),
            }),
        }
    }
    scan.ready.sort_by(|a, b| a.label.cmp(&b.label));
    scan
}

fn scan() -> Result<Scan> {
    Ok(inspect(&native::scan()?, cfg!(windows)))
}

fn apply(current: Scan, expected: &str) -> Result<Disk> {
    let entry = current
        .ready
        .into_iter()
        .find(|item| item.confirmation == expected)
        .context("卷、挂载点或目录已变化，请重新预览并确认")?;
    ensure!(
        Disk::plan_init(&entry.root, entry.plan.role)? == entry.plan,
        "目录已变化，请重新确认"
    );
    let disk = Disk::init(&entry.root, entry.plan.role)?;
    let _lease = disk.lock(false)?;
    disk.validate_layout()?;
    Ok(disk)
}

pub fn run(confirm: Option<&str>) -> Result<()> {
    let current = scan()?;
    match confirm {
        Some(token) => output::json(&apply(current, token)?),
        None => output::json(&current),
    }
}

pub fn interactive() -> Result<Disk> {
    let report = scan()?;
    for item in report.blocked {
        println!("跳过 {:?} · {:?}", item.mount, item.reason);
    }
    ensure!(
        !report.ready.is_empty(),
        "没有合适的已挂载卷。请使用菜单 14 检查卷名、格式和挂载状态"
    );
    println!("每次处理一个卷。先核对外置设备、容量和路径。");
    if cfg!(windows) {
        println!("Windows 也可能列出非系统的内置 NVMe，务必核对磁盘编号。");
    }
    for (i, entry) in report.ready.iter().enumerate() {
        let state = if entry.plan.existing_id.is_some() {
            "已有标记"
        } else {
            "待初始化"
        };
        println!(
            "{}  {:?}  {:?}  {:.1} GB  {:?}  {:?}  {}",
            i + 1,
            entry.root,
            entry.filesystem,
            entry.bytes as f64 / 1e9,
            entry.device,
            entry.bus,
            state
        );
    }
    let chosen = &report.ready[menu::select(report.ready.len())?];
    println!("目标 {:?} · {:?}", chosen.root, chosen.plan.role);
    if let Some(id) = &chosen.plan.existing_id {
        println!("已初始化，盘 ID {id}，将直接选中。");
    } else {
        println!(
            "保留 {:?}\n新建 {:?}",
            chosen.plan.preserve, chosen.plan.create
        );
        ensure!(
            menu::yes("核对无误，确认只创建目录和标记？不格式化，不移动原件。[y/N]")?,
            "已取消"
        );
    }
    let disk = apply(scan()?, &chosen.confirmation)?;
    println!("已选中 {:?}。菜单 16 可进行拔插校验。", disk.root);
    Ok(disk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    fn volume(path: &Path, label: &str, filesystem: &str) -> Volume {
        Volume {
            label: label.into(),
            mount: path.to_owned(),
            device: "demo-partition".into(),
            identity: "first".into(),
            filesystem: filesystem.into(),
            bus: "USB".into(),
            bytes: 500_000_000_000,
            eligible: true,
        }
    }

    #[test]
    fn role_and_format_match_the_host_and_never_initialize_other_partitions() {
        let tmp = tempfile::tempdir().unwrap();
        let mounts = ["DevMac", "Shared", "DevWin"].map(|name| tmp.path().join(name));
        for root in &mounts {
            fs::create_dir(root).unwrap();
        }
        let mut volumes = [
            volume(&mounts[0], "DevMac", "apfs"),
            volume(&mounts[1], "SHARED", "ExFAT"),
            volume(&mounts[2], "DevWin", "exfat"),
        ];
        let mac = inspect(&volumes, false);
        assert_eq!(mac.ready.len(), 2);
        assert_eq!(mac.blocked.len(), 1);
        assert_eq!(inspect(&volumes, true).ready.len(), 1);
        volumes[2].filesystem = "NTFS".into();
        let windows = inspect(&volumes, true);
        assert_eq!(windows.ready.len(), 2);
        assert!(mounts.iter().all(|m| !m.join("DevDisk").exists()));
        let token = &mac.ready[0].confirmation;
        let disk = apply(inspect(&volumes, false), token).unwrap();
        assert_eq!(disk.marker.role, Role::Mac);
        assert!(disk.profile("mac-arm64").is_ok());
        assert!(disk.profile("mac-x64").is_ok());
        assert!(apply(inspect(&volumes, false), token).is_err());
        assert!(!mounts[1].join("DevDisk").exists());
        assert!(!mounts[2].join("DevDisk").exists());
        let shared = apply(windows, &mac.ready[1].confirmation).unwrap();
        assert_eq!(shared.marker.role, Role::Shared);
        assert!(!mounts[2].join("DevDisk").exists());
    }

    #[test]
    fn rejects_duplicate_names_internal_devices_and_changed_previews() {
        let tmp = tempfile::tempdir().unwrap();
        let first = volume(tmp.path(), "DevMac", "APFS");
        let current = |v: &Volume| inspect(std::slice::from_ref(v), false);
        let token = current(&first).ready.remove(0).confirmation;
        let mut other = first.clone();
        other.label = "DEVMAC".into();
        let duplicate = inspect(&[first.clone(), other], false);
        assert!(duplicate.ready.is_empty());
        other = first.clone();
        other.eligible = false;
        assert!(current(&other).ready.is_empty());
        other = first.clone();
        other.filesystem = "ExFAT".into();
        assert!(current(&other).ready.is_empty());
        other = first.clone();
        other.identity = "second".into();
        assert!(apply(current(&other), &token).is_err());
        assert!(!tmp.path().join("DevDisk").exists());
        fs::create_dir_all(tmp.path().join("DevDisk/Apps")).unwrap();
        assert!(apply(current(&first), &token).is_err());
        assert!(!tmp.path().join("DevDisk/devdisk.json").exists());
    }
}
