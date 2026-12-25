use super::{inventory, profiles, run, Action};
use crate::{
    manifest::Disk,
    menu::{ask, pick, select, yes},
    storage_scan,
};
use anyhow::{ensure, Context, Result};

fn local_profile() -> Result<String> {
    let mut names = profiles(&storage_scan::home()?)?;
    ensure!(!names.is_empty(), "未发现支持的 IDE 配置");
    for (i, name) in names.iter().enumerate() {
        println!("{}  {}", i + 1, name);
    }
    let index = select(names.len())?;
    Ok(names.swap_remove(index))
}

pub fn manage(selected: Option<&Disk>) -> Result<()> {
    println!("1 只读扫描    2 备份配置和插件清单    3 对比并按文件恢复");
    println!("4 本机离线回滚    5 补装单个 VS Code 扩展");
    let choice = ask("输入序号，回车返回")?;
    match choice.as_str() {
        "" => return Ok(()),
        "1" => return run(Action::Scan),
        "4" => {
            let undo = ask("输入上次恢复时显示的 undo 编号")?;
            let action = |confirm| Action::Rollback {
                undo: undo.clone(),
                confirm,
            };
            run(action(false))?;
            if yes("已关闭 IDE，确认回滚该文件？[y/N]")? {
                run(action(true))?;
            }
            return Ok(());
        }
        _ => ensure!(matches!(choice.as_str(), "2" | "3" | "5"), "无效操作"),
    }
    let chosen;
    let disk = if let Some(disk) = selected {
        disk
    } else {
        chosen = pick()?;
        &chosen
    };
    let _lease = disk.lock(false)?;
    let root = &disk.root;
    println!("当前盘 {root:?}，跨 Mac 和 Windows 使用时请先用主菜单 1 选择共享盘。");
    if choice == "2" {
        let profile = local_profile()?;
        let action = |confirm| Action::Backup {
            root: root.clone(),
            profile: profile.clone(),
            confirm,
        };
        run(action(false))?;
        if yes("已检查方案不含隐私，确认保存快照？[y/N]")? {
            run(action(true))?;
        }
        return Ok(());
    }
    let mut items = inventory(&root.join("Manifests"))?;
    items.retain(|item| item.get("revision").is_some());
    ensure!(!items.is_empty(), "此卷没有可用的 IDE 快照");
    for (i, item) in items.iter().enumerate() {
        println!("{}  {}", i + 1, item);
    }
    let item = &items[select(items.len())?];
    let revision = item["revision"].as_str().context("missing revision")?;
    let profile = if choice == "5" {
        "vscode".to_owned()
    } else {
        println!("选择本机目标 IDE");
        local_profile()?
    };
    run(Action::Diff {
        root: root.clone(),
        profile: profile.clone(),
        revision: revision.into(),
    })?;
    if choice == "5" {
        let extension = ask("输入缺失的扩展和版本，例如 redhat.java@1.2.3")?;
        let action = |confirm| Action::Install {
            root: root.clone(),
            revision: revision.into(),
            extension: extension.clone(),
            confirm,
        };
        run(action(false))?;
        if yes("核实扩展来源后，允许本机 VS Code 联网安装？[y/N]")? {
            run(action(true))?;
        }
        return Ok(());
    }
    let files = item["files"].as_array().context("invalid file list")?;
    if files.is_empty() || !yes("继续选择一份配置恢复？[y/N]")? {
        return Ok(());
    }
    for (i, file) in files.iter().enumerate() {
        println!("{}  {}", i + 1, file);
    }
    let file = files[select(files.len())?]
        .as_str()
        .context("missing file")?;
    let action = |confirm| Action::Apply {
        root: root.clone(),
        profile: profile.clone(),
        revision: revision.into(),
        file: file.into(),
        confirm,
    };
    run(action(false))?;
    if yes("信任来源并已关闭 IDE，确认恢复？记下输出中的 undo 编号。[y/N]")?
    {
        run(action(true))?;
    }
    Ok(())
}
