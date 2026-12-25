mod device;
mod disk;
mod guard;
mod manifest;
mod migration;
mod output;
mod scanner;
mod session;
mod simulator;
mod storage_scan;

use anyhow::Result;
use clap::{Parser, Subcommand};
use manifest::{Disk, Role};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "DevDisk Manager · 随盘开发环境")]
struct Cli {
    #[command(subcommand)]
    action: Option<Action>,
}
#[derive(Subcommand)]
enum Action {
    /// 检测本机和已挂载的开发盘
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// 查找软件。仅加 --versions 后运行 PATH 中的工具
    Scan {
        #[arg(long)]
        versions: bool,
        #[arg(long)]
        json: bool,
    },
    /// 只读扫描目录，或导入一份 macOS 的 du 报告
    ScanStorage {
        #[arg(long, conflicts_with = "audit")]
        home: Option<PathBuf>,
        #[arg(long)]
        audit: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// 在空文件夹创建布局，不分区、不格式化
    Init {
        #[arg(default_value = "./DevDisk")]
        root: PathBuf,
        #[arg(long, value_enum, default_value = "combined")]
        role: Role,
    },
    /// 在本地创建隔离的模拟盘
    Simulate {
        #[arg(long, default_value = "./simulator")]
        root: PathBuf,
    },
    /// 验证盘标记与目录
    Validate {
        #[arg(default_value = ".")]
        root: PathBuf,
    },
    /// 查看隔离的环境变量，模拟盘可指定 --profile
    Env {
        root: PathBuf,
        #[arg(long)]
        profile: Option<String>,
    },
    /// 指定 --confirm 后打开独立终端或运行 -- 后面的程序
    Run {
        root: PathBuf,
        #[arg(long)]
        confirm: bool,
        #[arg(last = true)]
        command: Vec<std::ffi::OsString>,
    },
    /// 监听开发盘，逐次确认。--once 只列出当前盘
    Watch {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        once: bool,
    },
    /// 在当前平台的独立工作区克隆 Git 项目
    Clone {
        root: PathBuf,
        url: String,
        name: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 只读预估容量和未通过检查的条目
    Plan {
        source: PathBuf,
        destination: PathBuf,
    },
    /// 校验备份文件及目录
    Verify { path: PathBuf },
    /// 验证后恢复至新目录
    Restore {
        source: PathBuf,
        destination: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    /// 显式确认后复制
    Copy {
        source: PathBuf,
        destination: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
}
fn main() -> Result<()> {
    match Cli::parse()
        .action
        .unwrap_or(Action::Doctor { json: false })
    {
        Action::Doctor { json } => {
            let host = device::detect();
            let tools = scanner::scan(false);
            let disks = disk::candidates(None);
            if json {
                return output::json(
                    &serde_json::json!({"host":host,"software":tools,"disks":disks}),
                );
            }
            println!(
                "{} {} {} ({})",
                host.os, host.os_version, host.architecture, host.hostname
            );
            output::tools(&tools);
            println!("DevDisks: {}", disks.len());
            for disk in disks {
                println!("{} {}", disk.marker.disk_id, disk.root.display())
            }
        }
        Action::Scan { versions, json } => {
            let tools = scanner::scan(versions);
            if json {
                return output::json(&tools);
            }
            output::tools(&tools);
        }
        Action::ScanStorage { home, audit, json } => {
            let report = if let Some(path) = audit {
                storage_scan::audit(std::str::from_utf8(&guard::small_file(
                    &path,
                    8 * 1024 * 1024,
                )?)?)?
            } else if let Some(path) = home {
                storage_scan::scan(&path, false)?
            } else {
                storage_scan::scan(&storage_scan::home()?, true)?
            };
            if json {
                return output::json(&report);
            }
            output::storage(&report);
        }
        Action::Init { root, role } => output::json(&Disk::init(&root, role)?)?,
        Action::Simulate { root } => output::json(&simulator::create(&root)?)?,
        Action::Validate { root } => {
            let disk = Disk::discover(&root)?;
            let _lock = disk.lock(false)?;
            output::json(&disk)?;
        }
        Action::Env { root, profile } => output::json(&session::Environment::read(
            &Disk::open(&root)?,
            profile.as_deref(),
        )?)?,
        Action::Run {
            root,
            confirm,
            command,
        } => session::run(&Disk::open(&root)?, &command, confirm)?,
        Action::Watch { root, once } => session::watch(root.as_deref(), once)?,
        Action::Clone {
            root,
            url,
            name,
            confirm,
        } => session::clone_project(&Disk::open(&root)?, &url, &name, confirm)?,
        Action::Plan {
            source,
            destination,
        } => output::json(&migration::plan(&source, &destination, false)?)?,
        Action::Verify { path } => output::json(&migration::verify(&path)?)?,
        Action::Restore {
            source,
            destination,
            confirm,
        } => {
            if confirm {
                output::json(&migration::execute(&source, &destination, true)?)?
            } else {
                migration::verify(&source)?;
                output::json(&migration::plan(&source, &destination, true)?)?
            }
        }
        Action::Copy {
            source,
            destination,
            confirm,
        } => {
            if confirm {
                output::json(&migration::execute(&source, &destination, false)?)?
            } else {
                output::json(&migration::plan(&source, &destination, false)?)?
            }
        }
    }
    Ok(())
}
