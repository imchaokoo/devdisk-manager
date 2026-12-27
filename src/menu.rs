use crate::{
    apps, disk, eject, ide,
    manifest::{nonce, Disk, Role},
    migration, output, sdk, session, simulator,
    storage_scan::{self, Advice},
};
use anyhow::{bail, ensure, Result};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

pub(crate) fn ask(prompt: &str) -> Result<String> {
    print!("{prompt} ");
    io::stdout().flush()?;
    let mut text = String::new();
    ensure!(io::stdin().read_line(&mut text)? > 0, "input closed");
    Ok(text.trim().to_owned())
}
pub(crate) fn yes(prompt: &str) -> Result<bool> {
    Ok(ask(prompt)?.eq_ignore_ascii_case("y"))
}
pub(crate) fn select(len: usize) -> Result<usize> {
    let n = ask("输入序号，回车取消")?.parse::<usize>().unwrap_or(0);
    ensure!(n > 0 && n <= len, "已取消选择");
    Ok(n - 1)
}

fn selection(input: &str, count: usize) -> Result<Vec<usize>> {
    let mut selected = Vec::new();
    for part in input.split([',', '，']) {
        let n = part.trim().parse::<usize>()?;
        ensure!((1..=count).contains(&n), "序号超出范围");
        ensure!(!selected.contains(&(n - 1)), "重复的序号");
        selected.push(n - 1);
    }
    Ok(selected)
}

pub(crate) fn pick() -> Result<Disk> {
    let mut disks = disk::candidates(None);
    for (i, d) in disks.iter().enumerate() {
        println!(
            "{}  {:?}  {:?}  {}",
            i + 1,
            d.root,
            d.marker.role,
            d.marker.disk_id
        );
    }
    if disks.is_empty() {
        let root = ask("未自动发现开发盘。可输入已初始化的目录，或回车取消")?;
        ensure!(!root.is_empty(), "已取消");
        return Disk::open(root.as_ref());
    }
    let index = select(disks.len())?;
    Ok(disks.swap_remove(index))
}

fn migrate(disk: &Disk) -> Result<()> {
    session::Environment::read(disk, None)?;
    println!("正在统计本机开发目录。大目录可能需要一些时间。");
    let report = storage_scan::scan(&storage_scan::home()?, true)?;
    output::storage(&report);
    let choices: Vec<_> = report
        .entries
        .iter()
        .filter(|e| {
            (e.advice == Advice::CopyCandidate && e.skipped == 0)
                || (cfg!(target_os = "macos")
                    && e.category == "Application"
                    && apps::supported(&e.path))
        })
        .collect();
    ensure!(!choices.is_empty(), "没有找到支持自动复制的目录或应用");
    println!("\n普通目录可多选，Mac 应用请单独选择。包含 Git 仓库的项目请用菜单 5。");
    for (i, e) in choices.iter().enumerate() {
        println!(
            "{}  {:?}  {}",
            i + 1,
            e.path,
            storage_scan::format_bytes(e.bytes)
        )
    }
    let input = ask("输入序号，多个用逗号分隔，回车取消")?;
    if input.is_empty() {
        return Ok(());
    }
    let mut names = Vec::new();
    let selected = selection(&input, choices.len())?;
    for &index in &selected {
        let entry = choices[index];
        if entry.category == "Application" {
            ensure!(selected.len() == 1, "应用需单独选择");
            apps::import(disk, &entry.path, false)?;
            if yes("确认应用已关闭，复制到开发盘并保留本机原件？[y/N]")? {
                apps::import(disk, &entry.path, true)?
            }
            return Ok(());
        }
        names.push(entry.name.clone());
    }
    let previous = ask("新任务请回车。续传请输入原任务编号，并选择与上次相同的目录")?;
    let resume = !previous.is_empty();
    let id = if resume { previous } else { nonce() };
    println!(
        "任务编号 {id} · {}。中断后可用该编号继续。",
        names.join(", ")
    );
    if !migration::batch::run(disk, &id, &names, resume, false)? {
        bail!("发现受保护文件或可用空间不足，未复制任何内容");
    }
    if yes("确认源文件已停止写入且没有敏感内容，复制并校验？[y/N]")? {
        migration::batch::run(disk, &id, &names, resume, true)?;
        println!("校验通过，原件仍保留。");
    }
    Ok(())
}
fn initialize() -> Result<Disk> {
    let path = PathBuf::from(ask(
        "输入现有分区下的 DevDisk 完整路径，例如 /Volumes/DevMac/DevDisk 或 E:\\DevDisk",
    )?);
    ensure!(
        path.is_absolute() && path.file_name().is_some_and(|s| s == "DevDisk"),
        "请指定名为 DevDisk 的子目录"
    );
    let role = match ask("输入 1 开发分区，或 2 共享数据分区")?.as_str() {
        "1" if cfg!(target_os = "macos") => Role::Mac,
        "1" if cfg!(windows) => Role::Windows,
        "2" => Role::Shared,
        _ => bail!("此处仅支持 Mac 和 Windows，测试请选择模拟盘"),
    };
    println!("{path:?} · {role:?}");
    let plan = Disk::plan_init(&path, role)?;
    output::json(&plan)?;
    ensure!(
        yes("确认这是正确分区？仅创建文件夹和标记，不格式化。[y/N]")?,
        "已取消"
    );
    ensure!(
        Disk::plan_init(&path, role)? == plan,
        "目录已变化，请重新检查"
    );
    Disk::init(&path, role)
}

fn manage_sdk(disk: &Disk) -> Result<()> {
    use sdk::{Action, Tool};
    sdk::run(disk, Action::List)?;
    println!("1 导入新版本    2 选择默认版本    3 取消选择    4 校验已导入版本");
    let choice = ask("输入序号，回车返回")?;
    if choice.is_empty() {
        return Ok(());
    }
    ensure!(matches!(choice.as_str(), "1" | "2" | "3" | "4"), "无效操作");
    for (index, tool) in Tool::ALL.iter().enumerate() {
        println!("{}  {}", index + 1, tool.name());
    }
    let tool = Tool::ALL[select(Tool::ALL.len())?];
    if choice == "3" {
        sdk::run(
            disk,
            Action::Reset {
                tool,
                confirm: false,
            },
        )?;
        if yes("取消该工具的版本选择？盘上的文件将保留。[y/N]")? {
            sdk::run(
                disk,
                Action::Reset {
                    tool,
                    confirm: true,
                },
            )?;
        }
        return Ok(());
    }
    let version = ask("版本号（例如 21 或 22.22.0）")?;
    if choice == "4" {
        return sdk::run(disk, Action::Verify { tool, version });
    }
    if choice == "1" {
        let dirs: Vec<_> = sdk::discover::candidates(tool)?.into_iter().collect();
        for (i, path) in dirs.iter().enumerate() {
            println!("{}  {:?}", i + 1, path);
        }
        let input = ask("输入序号，或已解压的 SDK 目录绝对路径")?;
        let source = if let Ok(n) = input.parse::<usize>() {
            ensure!((1..=dirs.len()).contains(&n), "序号超出范围");
            dirs[n - 1].clone()
        } else {
            let path = PathBuf::from(input);
            ensure!(path.is_absolute(), "请输入完整绝对路径");
            path
        };
        let action = |confirm| Action::Import {
            tool,
            source: source.clone(),
            version: version.clone(),
            confirm,
        };
        sdk::run(disk, action(false))?;
        if !yes("已检查来源和私密内容，确认复制并保留原件？[y/N]")? {
            return Ok(());
        }
        sdk::run(disk, action(true))?;
        println!("导入校验通过。可单独选择是否启用。");
    }
    let select_version = |confirm| Action::Use {
        tool,
        version: version.clone(),
        confirm,
    };
    sdk::run(disk, select_version(false))?;
    if yes("信任此版本并设为本平台后续开发终端的默认版本？[y/N]")? {
        sdk::run(disk, select_version(true))?;
    }
    Ok(())
}

pub fn run() -> Result<()> {
    ensure!(io::stdin().is_terminal(), "interactive terminal required");
    let mut selected: Option<Disk> = None;
    loop {
        println!(
            "\nDevDisk Manager {} · {} · {}  当前目录 {:?}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            selected.as_ref().map(|d| &d.root)
        );
        println!(" 1 选择已连接的盘    2 手动初始化        3 本机扫描与选择复制");
        println!(" 4 独立开发终端      5 克隆 Git 项目     6 弹出检查");
        println!(" 7 监听插入并询问    8 使用本地模拟盘    9 仅查看扫描结果");
        println!("10 无盘自检         11 管理 SDK 版本    12 查找本机 SDK");
        println!("13 IDE 配置和插件   14 新盘只读检查     15 首次接盘向导");
        println!("16 拔插校验         17 AI 工具盘点       18 AI 配置快照       19 快照列表");
        println!("20 AI 恢复预览       21 AI 迁移链接检查    22 AI 单文件恢复");
        println!("23 AI 本机回滚       24 AI 主目录迁移与链接");
        println!("25 Skills 管理       26 MCP 配置检查");
        println!(" 0 退出");
        let input = ask("请选择")?;
        if input == "0" {
            break;
        }
        let mut action = || -> Result<()> {
            match input.as_str() {
                "1" => selected = Some(pick()?),
                "2" => selected = Some(initialize()?),
                "7" => session::watch(None, false)?,
                "8" => {
                    let path = storage_scan::home()?.join("DevDisk-Simulator");
                    println!("{path:?}");
                    if yes("创建或打开模拟盘？[y/N]")? {
                        selected = Some(simulator::create(&path)?)
                    }
                }
                "9" => output::storage(&storage_scan::scan(&storage_scan::home()?, true)?),
                "10" => {
                    migration::batch::self_test()?;
                    println!("无盘自检通过。临时样例已清理，未测试物理硬盘。");
                }
                "13" => ide::menu::manage(selected.as_ref())?,
                "17" => crate::ai::display()?,
                "19" => {
                    let root = ask("输入已挂载的 DevDisk 根目录")?;
                    crate::ai::list_snapshots(Path::new(&root))?;
                }
                "20" => {
                    let root = ask("输入已挂载的 DevDisk 根目录")?;
                    let snapshot = ask("输入快照 ID")?;
                    crate::ai::preview_restore(Path::new(&root), &snapshot)?;
                }
                "24" => crate::ai_links::actions::menu()?,
                "25" => crate::ai_links::skills::menu()?,
                "26" => {
                    let directory = ask("配置根目录（回车检查当前用户主目录）")?;
                    let path = (!directory.is_empty()).then(|| Path::new(&directory));
                    crate::mcp::run(path)?;
                }
                "21" => {
                    let root = ask("输入 DevDisk 绝对路径（可检查尚未连接的盘）")?;
                    let root = if root.is_empty() {
                        selected
                            .as_ref()
                            .map(|disk| disk.root.clone())
                            .ok_or_else(|| anyhow::anyhow!("请先指定盘路径"))?
                    } else {
                        PathBuf::from(root)
                    };
                    crate::ai_links::run(&root, None, false)?;
                }
                "22" => {
                    let root = PathBuf::from(ask("输入已挂载的 DevDisk 根目录")?);
                    let snapshot = ask("输入快照 ID")?;
                    let choices = [
                        ("codex", "config"),
                        ("pi", "settings"),
                        ("pi", "mcp_config"),
                        ("claude_code", "settings"),
                        ("claude_code", "mcp_config"),
                    ];
                    for (index, (tool, kind)) in choices.iter().enumerate() {
                        println!("{}  {tool}/{kind}", index + 1);
                    }
                    let (tool, kind) = choices[select(choices.len())?];
                    crate::ai::restore_selected(&root, &snapshot, tool, kind, false)?;
                    if yes("已检查可信快照内容并关闭目标工具，确认恢复单文件？[y/N]")?
                    {
                        crate::ai::restore_selected(&root, &snapshot, tool, kind, true)?;
                    }
                }
                "23" => {
                    let undo = ask("输入本机回滚编号")?;
                    crate::ai::rollback_restore(&undo, false)?;
                    if yes("已关闭目标工具，确认回滚？[y/N]")? {
                        crate::ai::rollback_restore(&undo, true)?;
                    }
                }
                "18" => {
                    let root = ask("输入已挂载的 DevDisk 根目录")?;
                    crate::ai::snapshot(Path::new(&root), false)?;
                    if yes("确认创建 AI 配置快照？[y/N]")? {
                        crate::ai::snapshot(Path::new(&root), true)?;
                    }
                }
                "14" => crate::volumes::run()?,
                "15" => selected = Some(crate::setup::interactive()?),
                "12" => {
                    for tool in sdk::Tool::ALL {
                        let paths = sdk::discover::candidates(tool)?;
                        if paths.is_empty() {
                            println!("{}  未发现独立目录", tool.name());
                        }
                        for path in paths {
                            println!("{}  {:?}", tool.name(), path);
                        }
                    }
                }
                "3" | "4" | "5" | "6" | "11" | "16" => {
                    if selected.is_none() {
                        selected = Some(pick()?)
                    }
                    let d = selected.as_ref().unwrap();
                    match input.as_str() {
                        "3" => migrate(d)?,
                        "11" => manage_sdk(d)?,
                        "16" => crate::probe::interactive(d)?,
                        "4" => {
                            session::run(d, &[], false)?;
                            if yes("确认信任此盘并启动独立终端？输入 exit 返回。[y/N]")?
                            {
                                session::run(d, &[], true)?
                            }
                        }
                        "5" => {
                            let url = ask("输入不带令牌的 Git 地址")?;
                            let name = ask("项目目录名")?;
                            session::clone_project(d, &url, &name, false)?;
                            if yes("确认克隆？[y/N]")? {
                                session::clone_project(d, &url, &name, true)?
                            }
                        }
                        _ => {
                            eject::request(d, None)?;
                            if !matches!(d.marker.role, Role::Combined | Role::Simulation)
                                && yes("确认所有分区已停止写入，请求系统弹出整个设备？[y/N]")?
                            {
                                eject::request(d, Some(&d.marker.disk_id))?;
                                selected = None;
                            }
                        }
                    }
                }
                _ => bail!("请输入有效序号"),
            }
            Ok(())
        };
        if let Err(e) = action() {
            eprintln!("{e:#}")
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_selection_is_one_based_and_rejects_invalid_items() {
        assert_eq!(selection("2, 1，3", 3).unwrap(), vec![1, 0, 2]);
        for bad in ["0", "4", "1,1", "1,", "..", ""] {
            assert!(selection(bad, 3).is_err());
        }
    }
}
