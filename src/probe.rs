//! A repeatable media check. An explicit write leaves the sample on the
//! selected volume so another host can verify it after a normal eject.
use crate::{guard, manifest::Disk, menu, output};
use anyhow::{ensure, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs, io::ErrorKind, path::PathBuf};

const NAME: &str = "devdisk-probe-v1.bin";
const SIZE: usize = 1024 * 1024;

pub enum Action<'a> {
    Inspect,
    Write(&'a str),
    Remove(&'a str),
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum State {
    Absent,
    WrittenAndVerified,
    Verified,
    Removed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    disk_id: &'a str,
    file: PathBuf,
    bytes: usize,
    state: State,
    sha256: String,
}

fn sample(id: &str) -> Vec<u8> {
    let mut data = vec![0; SIZE];
    let seed = Sha256::digest(format!("DevDisk probe v1\n{id}"));
    for (i, chunk) in data.chunks_exact_mut(32).enumerate() {
        chunk.copy_from_slice(&seed);
        chunk[..8].copy_from_slice(&(i as u64).to_le_bytes());
    }
    data
}

fn check<'a>(disk: &'a Disk, action: Action<'_>) -> Result<Report<'a>> {
    let id = &disk.marker.disk_id;
    if let Action::Write(expected) | Action::Remove(expected) = action {
        ensure!(expected == id, "盘 ID 已变化，请重新选择开发盘");
    }
    let _lease = disk.lock(!matches!(action, Action::Inspect))?;
    disk.validate_layout()?;
    let dir = guard::directory(&disk.root.join("Manifests"))?;
    let file = dir.join(NAME);
    let data = sample(id);
    let sha256 = format!("{:x}", Sha256::digest(&data));
    let present = match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
        Ok(_) => true,
    };
    let verify = || -> Result<()> {
        ensure!(
            guard::directory(&disk.root.join("Manifests"))? == dir
                && guard::small_file(&file, SIZE as u64)? == data,
            "样例损坏或与盘标记不匹配。已保留文件，暂停迁移并检查设备"
        );
        Ok(())
    };
    let state = match action {
        Action::Inspect if !present => State::Absent,
        Action::Inspect => {
            verify()?;
            State::Verified
        }
        Action::Write(_) => {
            ensure!(!present, "样例路径已存在，不会覆盖");
            ensure!(fs2::available_space(&dir)? >= SIZE as u64, "可用空间不足");
            guard::new_file(&file, &data)?;
            verify()?;
            State::WrittenAndVerified
        }
        Action::Remove(_) => {
            ensure!(present, "未找到样例");
            verify()?;
            fs::remove_file(&file)?;
            State::Removed
        }
    };
    Ok(Report {
        disk_id: id,
        file,
        bytes: SIZE,
        state,
        sha256,
    })
}

pub fn run(disk: &Disk, action: Action<'_>) -> Result<()> {
    output::json(&check(disk, action)?)
}

pub fn interactive(disk: &Disk) -> Result<()> {
    let result = check(disk, Action::Inspect)?;
    println!("样例路径 {:?} · 盘 ID {}", result.file, result.disk_id);
    if result.state == State::Absent {
        if menu::yes("确认写入并读回 1 MiB 样例，保留到下次插盘校验？[y/N]")? {
            run(disk, Action::Write(result.disk_id))?;
            println!("首次读写通过。请先安全弹出，重新插入后用菜单 1 选同一卷，再选 16。");
        }
    } else {
        println!("当前样例完整，SHA-256 {}", result.sha256);
        if menu::yes("已核对重插前的盘 ID 和摘要，确认移除此样例？[y/N]")? {
            run(disk, Action::Remove(result.disk_id))?;
        }
    }
    Ok(())
}

pub fn rehearse(disk: &Disk) -> Result<()> {
    ensure!(
        disk.marker.role == crate::manifest::Role::Simulation,
        "sample rehearsal needs a simulator"
    );
    let id = &disk.marker.disk_id;
    let written = check(disk, Action::Write(id))?;
    let moved = disk.root.with_file_name("remounted");
    guard::absent(&moved)?;
    fs::rename(&disk.root, &moved)?;
    let reopened = Disk::open(&moved)?;
    let result = check(&reopened, Action::Inspect)?;
    ensure!(
        result.state == State::Verified && result.sha256 == written.sha256,
        "sample verification failed"
    );
    check(&reopened, Action::Remove(id))?;
    ensure!(
        check(&reopened, Action::Inspect)?.state == State::Absent,
        "sample cleanup failed"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_changes_require_exclusive_access_and_same_disk() {
        let temp = tempfile::tempdir().unwrap();
        let disk = crate::simulator::create(temp.path()).unwrap();
        let lease = disk.lock(false).unwrap();
        let id = &disk.marker.disk_id;
        assert!(check(&disk, Action::Write(id)).is_err());
        drop(lease);
        let result = check(&disk, Action::Write(id)).unwrap();
        assert_eq!(fs::metadata(&result.file).unwrap().len(), SIZE as u64);
        let other = tempfile::tempdir().unwrap();
        let second = crate::simulator::create(other.path()).unwrap();
        let path = second.root.join("Manifests").join(NAME);
        fs::copy(&result.file, &path).unwrap();
        assert!(check(&second, Action::Inspect).is_err());
        assert!(check(&second, Action::Remove(&second.marker.disk_id)).is_err());
        assert!(path.is_file());
    }
}
