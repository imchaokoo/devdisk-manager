use crate::{
    apps, disk, eject,
    manifest::{nonce, Disk, Role},
    migration, output, session, simulator,
    storage_scan::{self, Advice},
};
use anyhow::{bail, ensure, Result};
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

fn ask(prompt: &str) -> Result<String> {
    print!("{prompt} ");
    io::stdout().flush()?;
    let mut text = String::new();
    ensure!(io::stdin().read_line(&mut text)? > 0, "input closed");
    Ok(text.trim().to_owned())
}
fn yes(prompt: &str) -> Result<bool> {
    Ok(ask(prompt)?.eq_ignore_ascii_case("y"))
}
fn select(len: usize) -> Result<usize> {
    let n = ask("输入序号，回车取消")?.parse::<usize>().unwrap_or(0);
    ensure!(n > 0 && n <= len, "已取消选择");
    Ok(n - 1)
}

fn pick() -> Result<Disk> {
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
    let env = session::Environment::read(disk, None)?;
    println!("正在统计本机开发目录。大目录可能需要一些时间。");
    let report = storage_scan::scan(&storage_scan::home()?, true)?;
    output::storage(&report);
    let choices: Vec<_> = report
        .entries
        .iter()
        .filter(|e| {
            e.advice == Advice::CopyCandidate
                || (cfg!(target_os = "macos")
                    && e.category == "Application"
                    && apps::supported(&e.path))
        })
        .collect();
    ensure!(!choices.is_empty(), "没有找到支持自动复制的目录或应用");
    println!("\n请选择一项。包含 Git 仓库的工作区请用菜单中的克隆功能。");
    for (i, e) in choices.iter().enumerate() {
        println!(
            "{}  {:?}  {}",
            i + 1,
            e.path,
            storage_scan::format_bytes(e.bytes)
        )
    }
    let entry = choices[select(choices.len())?];
    if entry.category == "Application" {
        apps::import(disk, &entry.path, false)?;
        if yes("确认应用已关闭，复制到开发盘并保留本机原件？[y/N]")? {
            apps::import(disk, &entry.path, true)?
        }
        return Ok(());
    }
    let dest = env
        .directory
        .join("Imports")
        .join(format!("{}-{}", entry.name, nonce()));
    let plan = migration::plan(&entry.path, &dest, false)?;
    output::json(&plan)?;
    ensure!(
        plan.blocked_entries == 0 && plan.enough_space,
        "存在受保护文件、链接或空间不足。未复制任何数据。"
    );
    if yes("确认源文件已停止写入且没有敏感内容，复制并校验？[y/N]")? {
        let _guard = disk.lock(false)?;
        output::json(&migration::execute(&entry.path, &dest, false)?)?;
        println!("校验通过，原件仍保留。");
    }
    Ok(())
}
fn initialize() -> Result<Disk> {
    let path = PathBuf::from(ask(
        "输入现有分区下的空目录完整路径，例如 /Volumes/DevMac/DevDisk 或 E:\\DevDisk",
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
    ensure!(
        yes("确认这是正确分区？仅创建文件夹和标记，不格式化。[y/N]")?,
        "已取消"
    );
    Disk::init(&path, role)
}

pub fn run() -> Result<()> {
    ensure!(io::stdin().is_terminal(), "interactive terminal required");
    let mut selected: Option<Disk> = None;
    loop {
        println!("\nDevDisk Manager {}   当前目录 {:?}\n1 选择已连接的盘      2 初始化空目录       3 本机扫描与选择复制\n4 独立开发终端        5 克隆 Git 项目      6 弹出检查\n7 监听插入并询问      8 使用本地模拟盘     9 仅查看扫描结果\n0 退出",env!("CARGO_PKG_VERSION"),selected.as_ref().map(|d|&d.root));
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
                "3" | "4" | "5" | "6" => {
                    if selected.is_none() {
                        selected = Some(pick()?)
                    }
                    let d = selected.as_ref().unwrap();
                    match input.as_str() {
                        "3" => migrate(d)?,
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
