mod ai;
mod ai_links;
mod apps;
mod config;
mod device;
mod disk;
mod eject;
mod guard;
mod ide;
mod manifest;
mod mcp;
mod menu;
mod migration;
mod migration_plan;
mod output;
mod probe;
mod scanner;
mod sdk;
mod session;
mod setup;
mod simulator;
mod storage_scan;
mod volumes;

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
    /// 中文操作菜单
    Menu,
    /// 只读盘点 Pi、Codex、Claude Code 的已知配置位置
    AiScan {
        #[arg(long)]
        json: bool,
    },
    /// 只读检查 AI 工具主目录、SSD 软链接及本机备份
    AiLinks {
        root: PathBuf,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// 预览或显式确认 AI 主目录迁移、链接建立和迁回本机
    AiHome {
        #[command(subcommand)]
        action: ai_links::actions::Action,
    },
    /// 只读检查已知 JSON MCP 配置，隐藏全部配置值；不验证运行时兼容性
    McpScan {
        /// 指定配置目录；默认当前用户主目录
        #[arg(long)]
        directory: Option<PathBuf>,
    },
    /// Skills 清单、版本库、导出与安装
    Skills {
        #[command(subcommand)]
        action: ai_links::skills::Action,
    },
    /// Preview or explicitly create a safe AI CLI configuration snapshot
    AiSnapshot {
        root: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    /// List validated AI configuration snapshots on a DevDisk
    AiSnapshots { root: PathBuf },
    /// Compare two AI snapshot manifests without changing local files
    AiDiff {
        root: PathBuf,
        left: String,
        right: String,
    },
    /// Verify and preview restoring an AI configuration snapshot; never writes files
    AiRestorePreview { root: PathBuf, snapshot: String },
    /// Preview or restore one selected file from a trusted AI snapshot
    AiRestore {
        root: PathBuf,
        snapshot: String,
        tool: String,
        kind: String,
        #[arg(long)]
        confirm: bool,
    },
    /// Roll back a local AI configuration restore, including without the SSD
    AiRollback {
        undo: String,
        #[arg(long)]
        confirm: bool,
    },
    /// IDE 配置快照、差异、离线回滚和插件管理
    Ide {
        #[command(subcommand)]
        action: ide::Action,
    },
    /// 复制受支持的 Mac 应用并检查签名
    ImportApp {
        root: PathBuf,
        source: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    /// 先检查会话占用，传入 --confirm 盘 ID 才请求系统弹出
    Eject {
        root: PathBuf,
        #[arg(long, value_name = "DISK_ID")]
        confirm: Option<String>,
    },
    /// 配置模板备份、应用和本机回滚
    Config {
        #[command(subcommand)]
        action: config::Action,
    },
    /// 只读查看 DevMac、DevWin、Shared 是否已挂载和初始化
    Volumes,
    /// 预览本机可准备的卷。确认码绑定当前卷、挂载点和目录计划
    Setup {
        #[arg(long, value_name = "TOKEN")]
        confirm: Option<String>,
    },
    /// 校验重插后的样例，默认只读。写入或清理需要指定当前盘 ID
    Probe {
        root: PathBuf,
        #[arg(long, value_name = "DISK_ID", conflicts_with = "remove")]
        write: Option<String>,
        #[arg(long, value_name = "DISK_ID")]
        remove: Option<String>,
    },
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
    /// 仅统计应用大小，按占用空间降序排列
    ScanApps {
        #[arg(long)]
        home: Option<PathBuf>,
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
        /// 只检查并列出保留和待创建的目录
        #[arg(long)]
        preview: bool,
    },
    /// 用临时样例演练中断续传、校验及恢复，无需连接 SSD
    SelfTest,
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
    /// 只读查找本机常见 SDK 目录，无需开发盘
    ScanSdks,
    /// 管理当前平台的 SDK 版本和导入校验
    Sdk {
        root: PathBuf,
        #[command(subcommand)]
        action: sdk::Action,
    },
    /// 查看隔离的环境变量，模拟盘可指定 --profile
    Env {
        root: PathBuf,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        sdk: Vec<sdk::Pin>,
    },
    /// 指定 --confirm 后打开独立终端或运行 -- 后面的程序
    Run {
        root: PathBuf,
        #[arg(long)]
        confirm: bool,
        #[arg(long)]
        sdk: Vec<sdk::Pin>,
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
    /// plan [盘根目录] 预估整机迁移，plan 来源 目标 逐项检查单个目录
    Plan {
        root_or_source: Option<PathBuf>,
        destination: Option<PathBuf>,
        #[arg(long, conflicts_with = "destination")]
        home: Option<PathBuf>,
        #[arg(long, conflicts_with = "destination")]
        profile: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// 校验备份文件及目录
    Verify { path: PathBuf },
    /// 批量复制选中的 Books、Knowledge、Source、Workspace。默认只预览
    Batch {
        root: PathBuf,
        id: String,
        #[arg(required = true)]
        items: Vec<String>,
        #[arg(long)]
        resume: bool,
        #[arg(long)]
        confirm: bool,
    },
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
        Action::AiLinks {
            root,
            profile,
            json,
        } => ai_links::run(&root, profile.as_deref(), json)?,
        Action::AiHome { action } => ai_links::actions::run(action)?,
        Action::McpScan { directory } => mcp::run(directory.as_deref())?,
        Action::Skills { action } => ai_links::skills::run(action)?,
        Action::AiSnapshot { root, confirm } => ai::snapshot(&root, confirm)?,
        Action::AiSnapshots { root } => ai::list_snapshots(&root)?,
        Action::AiDiff { root, left, right } => ai::diff_snapshots(&root, &left, &right)?,
        Action::AiRestorePreview { root, snapshot } => ai::preview_restore(&root, &snapshot)?,
        Action::AiRestore {
            root,
            snapshot,
            tool,
            kind,
            confirm,
        } => ai::restore_selected(&root, &snapshot, &tool, &kind, confirm)?,
        Action::AiRollback { undo, confirm } => ai::rollback_restore(&undo, confirm)?,
        Action::AiScan { json } => {
            if json {
                output::json(&ai::scan()?)?;
            } else {
                ai::display()?;
            }
        }
        Action::Ide { action } => ide::run(action)?,
        Action::Config { action } => config::run(action)?,
        Action::Eject { root, confirm } => eject::request(&Disk::open(&root)?, confirm.as_deref())?,
        Action::Menu => menu::run()?,
        Action::Volumes => volumes::run()?,
        Action::Setup { confirm } => setup::run(confirm.as_deref())?,
        Action::ImportApp {
            root,
            source,
            confirm,
        } => apps::import(&Disk::open(&root)?, &source, confirm)?,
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
        Action::ScanApps { home, json } => {
            let report = match home {
                Some(path) => storage_scan::scan_apps(&path, false)?,
                None => storage_scan::scan_apps(&storage_scan::home()?, true)?,
            };
            if json {
                return output::json(&report);
            }
            output::storage(&report);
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
        Action::Init {
            root,
            role,
            preview,
        } => {
            if preview {
                output::json(&Disk::plan_init(&root, role)?)?;
            } else {
                output::json(&Disk::init(&root, role)?)?;
            }
        }
        Action::Probe {
            root,
            write,
            remove,
        } => {
            let action = if let Some(id) = write.as_deref() {
                probe::Action::Write(id)
            } else if let Some(id) = remove.as_deref() {
                probe::Action::Remove(id)
            } else {
                probe::Action::Inspect
            };
            probe::run(&Disk::open(&root)?, action)?;
        }
        Action::SelfTest => migration::batch::self_test()?,
        Action::Simulate { root } => output::json(&simulator::create(&root)?)?,
        Action::Validate { root } => {
            let disk = Disk::discover(&root)?;
            let _lock = disk.lock(false)?;
            disk.validate_layout()?;
            output::json(&disk)?;
        }
        Action::ScanSdks => {
            let mut found = std::collections::BTreeMap::new();
            for tool in sdk::Tool::ALL {
                found.insert(tool, sdk::discover::candidates(tool)?);
            }
            output::json(&found)?;
        }
        Action::Sdk { root, action } => sdk::run(&Disk::open(&root)?, action)?,
        Action::Env { root, profile, sdk } => output::json(&session::Environment::with_pins(
            &Disk::open(&root)?,
            profile.as_deref(),
            &sdk,
        )?)?,
        Action::Run {
            root,
            confirm,
            sdk,
            command,
        } => session::run_with_pins(&Disk::open(&root)?, &command, confirm, &sdk)?,
        Action::Watch { root, once } => session::watch(root.as_deref(), once)?,
        Action::Clone {
            root,
            url,
            name,
            confirm,
        } => session::clone_project(&Disk::open(&root)?, &url, &name, confirm)?,
        Action::Plan {
            root_or_source,
            destination,
            home,
            profile,
            json,
        } => {
            if let Some(destination) = destination {
                let source = root_or_source.ok_or_else(|| anyhow::anyhow!("missing source"))?;
                output::json(&migration::plan(&source, &destination, false)?)?;
            } else {
                let root = root_or_source.unwrap_or_else(|| PathBuf::from("./DevDisk"));
                migration_plan::preview(&root, home.as_deref(), profile.as_deref(), json)?;
            }
        }
        Action::Verify { path } => output::json(&migration::verify(&path)?)?,
        Action::Batch {
            root,
            id,
            items,
            resume,
            confirm,
        } => {
            migration::batch::run(&Disk::open(&root)?, &id, &items, resume, confirm)?;
        }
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
