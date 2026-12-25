//! Platform-specific SDKs. Active settings contain version labels, never
//! absolute paths, shell fragments or user-supplied environment variables.
pub mod discover;
mod import;
mod launcher;

use crate::{guard, manifest::Disk, output, session};
use anyhow::{ensure, Context, Result};
use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    str::FromStr,
};

const ACTIVE: &str = ".devdisk-active.json";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    #[value(alias = "java")]
    Jdk,
    Maven,
    Gradle,
    Flutter,
    Node,
    Python,
    Rust,
}

impl Tool {
    pub const ALL: [Self; 7] = [
        Self::Jdk,
        Self::Maven,
        Self::Gradle,
        Self::Flutter,
        Self::Node,
        Self::Python,
        Self::Rust,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Jdk => "jdk",
            Self::Maven => "maven",
            Self::Gradle => "gradle",
            Self::Flutter => "flutter",
            Self::Node => "node",
            Self::Python => "python",
            Self::Rust => "rust",
        }
    }

    pub fn variable(self) -> Option<&'static str> {
        match self {
            Self::Jdk => Some("JAVA_HOME"),
            Self::Maven => Some("MAVEN_HOME"),
            Self::Gradle => Some("GRADLE_HOME"),
            Self::Flutter => Some("FLUTTER_ROOT"),
            _ => None,
        }
    }
}

#[derive(Subcommand)]
pub enum Action {
    /// 查看本平台已准备的版本及当前选择
    List,
    /// 导入解压后的工具目录，保留原件。版本号由用户指定
    Import {
        #[arg(value_enum)]
        tool: Tool,
        version: String,
        source: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    /// 选择默认版本，仅对本平台后续的开发会话生效
    Use {
        #[arg(value_enum)]
        tool: Tool,
        version: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 取消工具的版本选择，保留所有已导入的版本
    Reset {
        #[arg(value_enum)]
        tool: Tool,
        #[arg(long)]
        confirm: bool,
    },
    /// 依据导入时生成的清单核对内容
    Verify {
        #[arg(value_enum)]
        tool: Tool,
        version: String,
    },
}

fn check_version(tag: &str) -> Result<()> {
    ensure!(
        (1..=48).contains(&tag.len())
            && tag.as_bytes()[0].is_ascii_digit()
            && !tag.contains("..")
            && !tag.ends_with('.')
            && tag
                .bytes()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase() || b".+-_".contains(&c)),
        "use a version like 21, 17.0.12+7 or 22.22.0"
    );
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Pin(Tool, String);

impl FromStr for Pin {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let (tool, version) = input.split_once('=').context("use --sdk jdk=21")?;
        let tool = Tool::from_str(tool, true).map_err(anyhow::Error::msg)?;
        check_version(version)?;
        Ok(Self(tool, version.to_owned()))
    }
}

pub type Versions = BTreeMap<Tool, String>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    schema: u8,
    disk_id: String,
    profile: String,
    versions: Versions,
}

fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(!guard::linked(&m), "unsafe SDK path: {}", path.display());
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn settings(disk: &Disk, root: &Path, profile: &str) -> Result<Settings> {
    let path = root.join(ACTIVE);
    if !present(&path)? {
        return Ok(Settings {
            schema: 1,
            disk_id: disk.marker.disk_id.clone(),
            profile: profile.to_owned(),
            versions: Versions::new(),
        });
    }
    let saved: Settings = serde_json::from_slice(&guard::small_file(&path, 16 * 1024)?)?;
    ensure!(
        saved.schema == 1 && saved.disk_id == disk.marker.disk_id && saved.profile == profile,
        "SDK settings do not match the disk and platform"
    );
    for version in saved.versions.values() {
        check_version(version)?;
    }
    Ok(saved)
}

fn version_parent(root: &Path, tool: Tool, create: bool) -> Result<PathBuf> {
    let mut parent = root.to_owned();
    for name in ["versions", tool.name()] {
        parent.push(name);
        if present(&parent)? {
            guard::directory(&parent)?;
        } else if create {
            fs::create_dir(&parent)?;
        }
    }
    Ok(parent)
}

fn version_dir(root: &Path, tool: Tool, tag: &str) -> Result<PathBuf> {
    check_version(tag)?;
    Ok(version_parent(root, tool, false)?.join(tag))
}

pub struct Resolved {
    pub selected: Versions,
    pub paths: Vec<(Tool, PathBuf, PathBuf)>,
}

pub fn resolve(disk: &Disk, profile: &str, root: &Path, pins: &[Pin]) -> Result<Resolved> {
    let mut selected = settings(disk, root, profile)?.versions;
    let mut pinned = BTreeSet::new();
    for Pin(tool, tag) in pins {
        ensure!(pinned.insert(*tool), "duplicate --sdk {}", tool.name());
        selected.insert(*tool, tag.clone());
    }
    let mut paths = Vec::new();
    for tool in Tool::ALL {
        let base = if let Some(tag) = selected.get(&tool) {
            let path = version_dir(root, tool, tag)?;
            launcher::inspect(&path, tool, profile)
                .with_context(|| format!("unavailable SDK {} {tag}", tool.name()))?;
            path
        } else {
            let legacy = root.join(tool.name());
            if !present(&legacy)? {
                continue;
            }
            guard::directory(&legacy)?;
            legacy
        };
        let bin = launcher::bin(&base, tool, profile);
        guard::directory(&bin)?;
        paths.push((tool, base, bin));
    }
    Ok(Resolved { selected, paths })
}

fn select(disk: &Disk, root: &Path, tool: Tool, tag: Option<&str>, confirm: bool) -> Result<()> {
    let profile = session::profile(disk, None)?;
    let mut state = settings(disk, root, profile)?;
    let previous = state.versions.remove(&tool);
    if let Some(tag) = tag {
        let path = version_dir(root, tool, tag)?;
        launcher::inspect(&path, tool, profile)?;
        state.versions.insert(tool, tag.to_owned());
    }
    if confirm {
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        tmp.write_all(&serde_json::to_vec_pretty(&state)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(root.join(ACTIVE))?;
    }
    output::json(&serde_json::json!({
        "profile": profile, "tool": tool, "previous": previous,
        "version": tag, "applied": confirm
    }))
}

fn list(disk: &Disk, root: &Path, profile: &str) -> Result<()> {
    let active = settings(disk, root, profile)?.versions;
    let mut entries = Vec::new();
    for tool in Tool::ALL {
        let parent = version_parent(root, tool, false)?;
        let mut tags = BTreeSet::new();
        if present(&parent)? {
            for entry in fs::read_dir(&parent)? {
                let tag = entry?.file_name().to_string_lossy().into_owned();
                if check_version(&tag).is_ok() {
                    tags.insert(tag);
                }
            }
        }
        if let Some(tag) = active.get(&tool) {
            tags.insert(tag.clone());
        }
        let legacy = root.join(tool.name());
        let mut versions: Vec<_> = tags.into_iter().map(Some).collect();
        if present(&legacy)? {
            versions.push(None);
        }
        for tag in versions {
            let dir = match &tag {
                Some(t) => parent.join(t),
                None => legacy.clone(),
            };
            let check = launcher::inspect(&dir, tool, profile);
            entries.push(serde_json::json!({
                "tool": tool, "version": tag, "path": dir,
                "selected": active.get(&tool) == tag.as_ref(),
                "launcher": check.as_ref().ok(),
                "error": check.as_ref().err().map(|e| format!("{e:#}"))
            }));
        }
    }
    output::json(&serde_json::json!({
        "profile": profile, "active": active, "installed": entries
    }))
}

pub fn run(disk: &Disk, action: Action) -> Result<()> {
    let write = matches!(
        action,
        Action::Import { confirm: true, .. }
            | Action::Use { confirm: true, .. }
            | Action::Reset { confirm: true, .. }
    );
    let _lease = disk.lock(write)?;
    let profile = session::profile(disk, None)?;
    let root = disk.profile(profile)?.join("SDK");
    match action {
        Action::List => list(disk, &root, profile),
        Action::Import {
            tool,
            version,
            source,
            confirm,
        } => import::install(&root, profile, tool, &version, &source, confirm),
        Action::Use {
            tool,
            version,
            confirm,
        } => select(disk, &root, tool, Some(&version), confirm),
        Action::Reset { tool, confirm } => select(disk, &root, tool, None, confirm),
        Action::Verify { tool, version } => import::verify(
            &version_dir(&root, tool, &version)?,
            profile,
            tool,
            &version,
        ),
    }
}
