//! Portable, content-addressed IDE snapshots. Never infer a host target from a drive.
pub mod menu;
mod plugins;
mod restore;
mod settings;

use crate::{guard, manifest::Disk, output, storage_scan};
use anyhow::{bail, ensure, Context, Result};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const MAX_FILE: u64 = 1 << 20;
const MAX_SNAPSHOT: u64 = 8 << 20;
const SCHEMES: [&str; 3] = ["codestyles", "colors", "keymaps"];
const SETTINGS: &str = "settings.json";

#[derive(Subcommand)]
pub enum Action {
    /// 只读扫描默认 VS Code 和版本化的 IDEA、DataGrip 配置及扩展
    Scan,
    /// 将选定的配置和插件清单存到开发盘或共享盘
    Backup {
        root: PathBuf,
        profile: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 查看盘上的快照编号、来源和文件名
    List { root: PathBuf },
    /// 对比可恢复配置和插件清单
    Diff {
        root: PathBuf,
        profile: String,
        revision: String,
    },
    /// 恢复单份配色、快捷键、代码风格或 VS Code 编辑偏好
    Apply {
        root: PathBuf,
        profile: String,
        revision: String,
        file: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 从本机还原上次修改前的文件，无需插盘
    Rollback {
        undo: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 通过本机 VS Code 安装清单中缺失的单个扩展，格式 publisher.name@1.2.3
    Install {
        root: PathBuf,
        revision: String,
        extension: String,
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(PartialEq, Eq)]
enum Product {
    Code,
    Idea,
    DataGrip,
}

fn product(name: &str) -> Result<Product> {
    if name == "vscode" {
        return Ok(Product::Code);
    }
    for (prefix, app) in [
        ("IntelliJIdea", Product::Idea),
        ("IdeaIC", Product::Idea),
        ("DataGrip", Product::DataGrip),
    ] {
        if let Some((year, release)) = name.strip_prefix(prefix).and_then(|s| s.split_once('.')) {
            if year.len() == 4
                && (1..=2).contains(&release.len())
                && year
                    .bytes()
                    .chain(release.bytes())
                    .all(|b| b.is_ascii_digit())
            {
                return Ok(app);
            }
        }
    }
    bail!("请选择扫描结果中的 IDE 配置名")
}

fn component(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !name.is_empty()
        && name.len() <= 180
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && !matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
        && !base
            .strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT"))
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-()+".contains(c))
}

fn valid_file(profile: &str, file: &str) -> Result<()> {
    if product(profile)? == Product::Code {
        ensure!(file == SETTINGS, "expected settings.json");
    } else {
        let (dir, name) = file.split_once('/').context("expected scheme file")?;
        let suffix = if dir == "colors" { ".icls" } else { ".xml" };
        ensure!(
            SCHEMES.contains(&dir) && component(name) && name.ends_with(suffix),
            "unsupported scheme"
        );
    }
    Ok(())
}

fn check_file(profile: &str, file: &str, body: &str) -> Result<()> {
    valid_file(profile, file)?;
    ensure!(body.len() <= MAX_FILE as usize, "oversized IDE file");
    if file == SETTINGS {
        ensure!(
            settings::export(body)?.as_deref() == Some(body),
            "unexpected editor setting"
        );
    } else {
        let prefix = match file.split_once('/').unwrap().0 {
            "colors" => "<scheme",
            "keymaps" => "<keymap",
            _ => "<code_scheme",
        };
        let xml = body.trim_start_matches('\u{feff}').trim_start();
        let raw = xml.to_ascii_lowercase();
        ensure!(
            (xml.starts_with(&format!("{prefix} ")) || xml.starts_with(&format!("{prefix}>")))
                && ![
                    "<!",
                    "<?",
                    "\0",
                    "password",
                    "token",
                    "bearer ",
                    "private key",
                    "api_key",
                    "apikey",
                    "jdbc:",
                    "file://",
                    "://",
                    "externaltools",
                    "macro."
                ]
                .iter()
                .any(|s| raw.contains(s)),
            "请复核方案，存在不支持的 XML 或敏感内容"
        );
    }
    Ok(())
}

fn child(root: &Path, relative: &str) -> Result<Option<PathBuf>> {
    match guard::checked(root, Path::new(relative)) {
        Ok(path) => Ok(Some(guard::directory(&path)?)),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn support() -> &'static str {
    if cfg!(target_os = "macos") {
        "Library/Application Support"
    } else if cfg!(windows) {
        "AppData/Roaming"
    } else {
        ".config"
    }
}

fn directory(home: &Path, profile: &str) -> Result<PathBuf> {
    let rel = match product(profile)? {
        Product::Code => format!("{}/Code/User", support()),
        _ => format!("{}/JetBrains/{profile}", support()),
    };
    child(home, &rel)?.context("请先在本机启动一次对应 IDE，再退出 IDE")
}

pub fn profiles(home: &Path) -> Result<Vec<String>> {
    let mut profiles = Vec::new();
    if child(home, &format!("{}/Code/User", support()))?.is_some() {
        profiles.push("vscode".to_owned());
    }
    if let Some(base) = child(home, &format!("{}/JetBrains", support()))? {
        for entry in fs::read_dir(base)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != "vscode" && product(&name).is_ok() && directory(home, &name).is_ok() {
                profiles.push(name);
            }
        }
    }
    profiles.sort();
    Ok(profiles)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema: u8,
    profile: String,
    files: BTreeMap<String, String>,
    plugins: plugins::Plugins,
    skipped_files: usize,
    skipped_plugins: usize,
}

impl Snapshot {
    fn summary(&self) -> Value {
        json!({
            "profile": self.profile, "files": self.files.keys().collect::<Vec<_>>(),
            "plugins": self.plugins, "skippedFiles": self.skipped_files,
            "skippedPlugins": self.skipped_plugins
        })
    }

    fn scan(home: &Path, profile: &str) -> Result<Self> {
        let dir = directory(home, profile)?;
        let (plugins, skipped_plugins) = plugins::inspect(home, &dir, profile)?;
        let mut files = BTreeMap::new();
        let mut skipped_files = 0;
        if profile == "vscode" {
            if let Some(s) = restore::read(&dir.join(SETTINGS))? {
                if let Some(body) = settings::export(&s)? {
                    files.insert(SETTINGS.to_owned(), body);
                }
            }
        } else {
            let mut total = 0;
            for folder in SCHEMES {
                let Some(base) = child(&dir, folder)? else {
                    continue;
                };
                for item in fs::read_dir(base)? {
                    let entry = item?;
                    let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                        skipped_files += 1;
                        continue;
                    };
                    let file = format!("{folder}/{name}");
                    let data = || -> Result<String> {
                        valid_file(profile, &file)?;
                        let body = String::from_utf8(guard::small_file(&entry.path(), MAX_FILE)?)?;
                        check_file(profile, &file, &body)?;
                        Ok(body)
                    };
                    if let Ok(body) = data() {
                        total += body.len();
                        ensure!(total <= MAX_SNAPSHOT as usize, "IDE snapshot too large");
                        files.insert(file, body);
                    } else {
                        skipped_files += 1;
                    }
                }
            }
        }
        Ok(Self {
            schema: 1,
            profile: profile.into(),
            files,
            plugins,
            skipped_files,
            skipped_plugins,
        })
    }
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn path(base: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid IDE revision"
    );
    Ok(base.join(format!("ide-{id}.json")))
}

fn load(base: &Path, id: &str) -> Result<Snapshot> {
    let data = guard::small_file(&path(base, id)?, MAX_SNAPSHOT)?;
    ensure!(hash(&data) == id, "snapshot checksum mismatch");
    let snap: Snapshot = serde_json::from_slice(&data)?;
    ensure!(snap.schema == 1, "unknown IDE snapshot schema");
    product(&snap.profile)?;
    for (file, body) in &snap.files {
        check_file(&snap.profile, file, body)?;
    }
    Ok(snap)
}

fn backup(home: &Path, base: &Path, profile: &str, confirm: bool) -> Result<Value> {
    let snap = Snapshot::scan(home, profile)?;
    let bytes = serde_json::to_vec_pretty(&snap)?;
    ensure!(bytes.len() <= MAX_SNAPSHOT as usize, "snapshot too large");
    let id = hash(&bytes);
    let dest = path(base, &id)?;
    let mut report = snap.summary();
    report["revision"] = json!(id);
    report["saved"] = json!(false);
    if confirm {
        ensure!(
            !snap.files.is_empty() || !snap.plugins.is_empty(),
            "无可保存的内容"
        );
        if !dest.try_exists()? {
            let mut temp = tempfile::NamedTempFile::new_in(base)?;
            use std::io::Write;
            temp.write_all(&bytes)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&dest)?;
        }
        load(base, &id)?;
        report["saved"] = json!(true);
    }
    Ok(report)
}

fn inventory(base: &Path) -> Result<Vec<Value>> {
    let mut reports = Vec::new();
    for entry in fs::read_dir(base)? {
        let name = entry?.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("ide-"))
            .and_then(|s| s.strip_suffix(".json"))
        {
            match load(base, id) {
                Ok(snap) => reports.push(json!({
                    "profile":snap.profile, "revision":id,
                    "files":snap.files.keys().collect::<Vec<_>>(), "plugins":snap.plugins.len()
                })),
                Err(_) => reports.push(json!({"invalid":name.to_string_lossy()})),
            }
        }
    }
    Ok(reports)
}

fn volume(root: &Path) -> Result<(fs::File, PathBuf)> {
    let disk = Disk::open(root)?;
    let lease = disk.lock(false)?;
    let base = guard::directory(&disk.root.join("Manifests"))?;
    Ok((lease, base))
}

pub fn run(action: Action) -> Result<()> {
    let home = storage_scan::home()?;
    match action {
        Action::Scan => {
            let mut found = Vec::new();
            for profile in profiles(&home)? {
                match Snapshot::scan(&home, &profile) {
                    Ok(snap) => found.push(snap.summary()),
                    Err(e) => found.push(json!({"profile":profile,"error":e.to_string()})),
                }
            }
            output::json(&found)
        }
        Action::Backup {
            root,
            profile,
            confirm,
        } => {
            let (_lease, base) = volume(&root)?;
            output::json(&backup(&home, &base, &profile, confirm)?)
        }
        Action::List { root } => {
            let (_lease, base) = volume(&root)?;
            output::json(&inventory(&base)?)
        }
        Action::Diff {
            root,
            profile,
            revision,
        } => {
            let (_lease, base) = volume(&root)?;
            let snap = load(&base, &revision)?;
            ensure!(
                product(&snap.profile)? == product(&profile)?,
                "IDE mismatch"
            );
            let dir = directory(&home, &profile)?;
            let (local, skipped) = plugins::inspect(&home, &dir, &profile)?;
            let mut files = BTreeMap::new();
            for (name, text) in &snap.files {
                files.insert(name, restore::preview(&dir, name, text)?);
            }
            output::json(&json!({
                "files":files, "plugins":plugins::compare(&snap.plugins, &local),
                "skippedLocalPlugins":skipped
            }))
        }
        Action::Apply {
            root,
            profile,
            revision,
            file,
            confirm,
        } => {
            let (_lease, base) = volume(&root)?;
            let snap = load(&base, &revision)?;
            ensure!(
                product(&snap.profile)? == product(&profile)?,
                "IDE mismatch"
            );
            let text = snap.files.get(&file).context("file not in snapshot")?;
            output::json(&restore::apply(&home, &profile, &file, text, confirm)?)
        }
        Action::Rollback { undo, confirm } => {
            output::json(&restore::rollback(&home, &undo, confirm)?)
        }
        Action::Install {
            root,
            revision,
            extension,
            confirm,
        } => {
            let (_lease, base) = volume(&root)?;
            let snap = load(&base, &revision)?;
            ensure!(snap.profile == "vscode", "only VS Code can install by ID");
            let dir = directory(&home, "vscode")?;
            let (local, _) = plugins::inspect(&home, &dir, "vscode")?;
            plugins::install(&home, &snap.plugins, &local, &extension, confirm)
        }
    }
}
