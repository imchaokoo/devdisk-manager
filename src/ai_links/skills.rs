//! Explicit, versioned Skill packages. Never loads or executes a skill.
use super::{
    actions::{
        copy_verified, directory_child, inspect_target, lock_local, private_directory,
        require_space, tree, Tool, Tree,
    },
    candidates, matches_candidate, profile, RootInfo, TOOLS,
};
use crate::{guard, manifest, migration, output, storage_scan};
use anyhow::{ensure, Context, Result};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

const LIBRARY: &str = "SkillLibrary";
const MANIFEST: &str = "manifest.json";
const PAYLOAD: &str = "Payload";

#[derive(Subcommand)]
pub enum Action {
    /// List direct user skill directories without executing their content
    List {
        tool: Tool,
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// List versions stored on the explicitly selected DevDisk
    Library { root: PathBuf },
    /// Store one skill as a content-addressed library revision
    Export {
        root: PathBuf,
        tool: Tool,
        name: String,
        #[arg(long)]
        home_disk: Option<PathBuf>,
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Install one revision into a missing skill directory, never overwrite
    Install {
        root: PathBuf,
        tool: Tool,
        name: String,
        revision: String,
        #[arg(long)]
        home_disk: Option<PathBuf>,
        #[arg(long)]
        confirm: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Package {
    schema: u8,
    name: String,
    revision: String,
    origin_tool: String,
    tree: Tree,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    operation: &'static str,
    library_disk_id: String,
    home_disk_id: Option<String>,
    tool: &'static str,
    name: String,
    revision: String,
    source: PathBuf,
    destination: PathBuf,
    existing: bool,
    tree: Tree,
}

fn safe_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 100
        || name.starts_with('.')
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
}

fn valid_revision(revision: &str) -> bool {
    revision.len() == 64
        && revision
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn skill_entry(path: &Path) -> Result<()> {
    guard::directory(path)?;
    let meta = fs::symlink_metadata(path.join("SKILL.md"))?;
    ensure!(
        !guard::linked(&meta) && meta.is_file() && meta.len() > 0 && meta.len() <= 1024 * 1024,
        "expected a regular nonempty SKILL.md (up to 1 MiB)"
    );
    Ok(())
}

fn skill_tree(path: &Path) -> Result<Tree> {
    skill_entry(path)?;
    for item in WalkDir::new(path).min_depth(1).follow_root_links(false) {
        let entry = item?;
        let rel = entry.path().strip_prefix(path)?;
        guard::checked(path, rel)?;
        ensure!(
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| !migration::private(name)),
            "skill contains a protected filename; review locally"
        );
    }
    tree(path, false)
}

fn open_disk(root: &Path) -> Result<manifest::Disk> {
    ensure!(
        root.is_absolute()
            && !root
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir)),
        "DevDisk root must be an absolute path without parent traversal"
    );
    manifest::Disk::open(root)
}

/// Resolve one local tool home. A link can only resolve to the fixed chain on
/// the user-selected, registered disk. No arbitrary links are canonicalized.
fn tool_home(
    home: &Path,
    tool: Tool,
    disk: Option<(&manifest::Disk, &Path)>,
    host: &str,
) -> Result<(PathBuf, Option<String>)> {
    let (_, local_name, folder) = tool.names();
    let local = home.join(local_name);
    let meta = fs::symlink_metadata(&local)?;
    if !guard::linked(&meta) {
        return Ok((guard::directory(&local)?, None));
    }
    let (disk, supplied) = disk.context("tool home is linked; specify its registered DevDisk")?;
    disk.profile(host)?;
    let prior = fs::read_link(&local)?;
    let root = RootInfo {
        path: supplied.to_owned(),
        canonical: Some(disk.root.clone()),
        status: "registered",
        disk_id: Some(disk.marker.disk_id.clone()),
    };
    let candidate = candidates(&root, host, folder)?
        .into_iter()
        .find(|candidate| matches_candidate(&root, candidate, &prior))
        .context("tool home links outside the selected DevDisk")?;
    let relative = candidate.path.strip_prefix(supplied)?;
    let target = inspect_target(&disk.root, &disk.root.join(relative))?
        .context("linked tool home is unavailable")?;
    Ok((target, Some(disk.marker.disk_id.clone())))
}

fn skill_parent(tool_home: &Path, tool: Tool) -> Result<PathBuf> {
    if matches!(tool, Tool::Pi) {
        let agent = guard::checked(tool_home, Path::new("agent"))?;
        Ok(guard::directory(&agent)?)
    } else {
        guard::directory(tool_home)
    }
}

fn existing_directory(path: &Path) -> Result<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(_) => Ok(Some(guard::directory(path)?)),
    }
}

fn read_package(dir: &Path, name: &str, revision: &str) -> Result<Package> {
    let package: Package =
        serde_json::from_slice(&guard::small_file(&dir.join(MANIFEST), 64 * 1024)?)?;
    ensure!(
        package.schema == 1
            && package.name == name
            && package.revision == revision
            && package.tree.sha256 == revision
            && TOOLS
                .iter()
                .any(|(tool, _, _)| *tool == package.origin_tool.as_str()),
        "invalid skill package manifest"
    );
    Ok(package)
}

fn verified_package(
    disk: &manifest::Disk,
    name: &str,
    revision: &str,
) -> Result<(PathBuf, Package)> {
    ensure!(
        safe_name(name) && valid_revision(revision),
        "invalid package name or revision"
    );
    let relative = Path::new(LIBRARY).join(name).join(revision);
    let dir = guard::checked(&disk.root, &relative)?;
    guard::directory(&dir)?;
    let package = read_package(&dir, name, revision)?;
    let payload = guard::checked(&dir, Path::new(PAYLOAD))?;
    ensure!(
        skill_tree(&payload)? == package.tree,
        "skill data differs from package manifest"
    );
    Ok((payload, package))
}

fn show(plan: &Plan, confirm: Option<&str>) -> Result<bool> {
    let token = format!("{:x}", Sha256::digest(serde_json::to_vec(plan)?));
    if let Some(provided) = confirm {
        ensure!(provided == token, "plan changed; preview again");
    }
    output::json(&serde_json::json!({
        "plan": plan,
        "confirmation": token,
        "preview": confirm.is_none(),
        "warning": "Skills may contain code, instructions or private data. Review trusted content and stop the AI tool. Nothing is executed by DevDisk."
    }))?;
    Ok(confirm.is_some())
}

fn local_list(parent: &Path) -> Result<()> {
    let root = parent.join("skills");
    let Some(root) = existing_directory(&root)? else {
        return output::json(&serde_json::json!({"path":root,"status":"missing","skills":[]}));
    };
    let mut items = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = fs::symlink_metadata(entry.path())?;
        let status = if guard::linked(&meta) {
            "blocked_link"
        } else if !safe_name(&name) {
            "unsupported_name"
        } else if skill_entry(&entry.path()).is_ok() {
            "candidate"
        } else {
            "not_a_supported_skill"
        };
        items.push(serde_json::json!({"name":name,"path":entry.path(),"status":status}));
    }
    items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    output::json(&serde_json::json!({"path":root,"skills":items}))
}

fn library_list(disk: &manifest::Disk) -> Result<()> {
    let root = disk.root.join(LIBRARY);
    let Some(root) = existing_directory(&root)? else {
        return output::json(&serde_json::json!({"path":root,"packages":[]}));
    };
    let mut packages = Vec::new();
    for skill in fs::read_dir(&root)? {
        let skill = skill?;
        let name = skill.file_name().to_string_lossy().into_owned();
        if !safe_name(&name) || guard::directory(&skill.path()).is_err() {
            continue;
        }
        for version in fs::read_dir(skill.path())? {
            let version = version?;
            let revision = version.file_name().to_string_lossy().into_owned();
            if !valid_revision(&revision) || guard::directory(&version.path()).is_err() {
                continue;
            }
            let package = match read_package(&version.path(), &name, &revision) {
                Ok(manifest) => serde_json::json!({
                    "name":name,"revision":revision,"status":"manifest_found",
                    "originTool":manifest.origin_tool,"bytes":manifest.tree.bytes
                }),
                Err(_) => serde_json::json!({
                    "name":name,"revision":revision,"status":"incomplete_or_invalid"
                }),
            };
            packages.push(package);
        }
    }
    packages.sort_by(|a, b| {
        (a["name"].as_str(), a["revision"].as_str())
            .cmp(&(b["name"].as_str(), b["revision"].as_str()))
    });
    output::json(&serde_json::json!({"path":root,"packages":packages}))
}

fn export(
    disk: &manifest::Disk,
    tool: Tool,
    name: &str,
    parent: &Path,
    home_disk_id: Option<String>,
    confirm: Option<&str>,
) -> Result<()> {
    ensure!(safe_name(name), "unsupported skill name");
    let skills = guard::directory(&parent.join("skills"))?;
    let source = guard::checked(&skills, Path::new(name))?;
    let expected = skill_tree(&source)?;
    let revision = expected.sha256.clone();
    let destination = disk.root.join(LIBRARY).join(name).join(&revision);
    ensure!(
        !destination.starts_with(&source) && !source.starts_with(&destination),
        "nested skill library and source"
    );
    let existing = inspect_target(&disk.root, &destination)?.is_some();
    if existing {
        let (_, package) = verified_package(disk, name, &revision)?;
        ensure!(
            package.tree == expected,
            "duplicate revision has different content"
        );
    } else {
        require_space(&disk.root, &expected)?;
    }
    let plan = Plan {
        operation: "export",
        library_disk_id: disk.marker.disk_id.clone(),
        home_disk_id,
        tool: tool.names().0,
        name: name.to_owned(),
        revision: revision.clone(),
        source,
        destination: destination.clone(),
        existing,
        tree: expected,
    };
    if !show(&plan, confirm)? || existing {
        return Ok(());
    }
    ensure!(
        skill_tree(&plan.source)? == plan.tree,
        "skill changed during export"
    );
    let library = directory_child(&disk.root, LIBRARY)?;
    let name_dir = directory_child(&library, name)?;
    ensure!(name_dir.join(&revision) == destination, "target changed");
    private_directory(&destination)?;
    let payload = destination.join(PAYLOAD);
    copy_verified(&plan.source, &payload, &plan.tree)?;
    ensure!(
        skill_tree(&payload)? == plan.tree,
        "skill changed during export"
    );
    let package = Package {
        schema: 1,
        name: name.to_owned(),
        revision,
        origin_tool: tool.names().0.to_owned(),
        tree: plan.tree,
    };
    guard::new_file(
        &destination.join(MANIFEST),
        &serde_json::to_vec_pretty(&package)?,
    )?;
    output::json(&package)
}

fn install(
    disk: &manifest::Disk,
    tool: Tool,
    name: &str,
    revision: &str,
    parent: &Path,
    home_disk_id: Option<String>,
    confirm: Option<&str>,
) -> Result<()> {
    let (source, package) = verified_package(disk, name, revision)?;
    let skills = parent.join("skills");
    let destination = skills.join(name);
    if let Some(dir) = existing_directory(&skills)? {
        guard::absent(&dir.join(name))?;
    }
    require_space(parent, &package.tree)?;
    let plan = Plan {
        operation: "install",
        library_disk_id: disk.marker.disk_id.clone(),
        home_disk_id,
        tool: tool.names().0,
        name: name.to_owned(),
        revision: revision.to_owned(),
        source,
        destination: destination.clone(),
        existing: false,
        tree: package.tree,
    };
    if !show(&plan, confirm)? {
        return Ok(());
    }
    // Staging is outside the skills discovery directory, and on the same filesystem.
    let staging = parent.join(format!(".devdisk-skill-install-{}", manifest::nonce()));
    private_directory(&staging)?;
    guard::new_file(
        &staging.join("plan.json"),
        &serde_json::to_vec_pretty(&plan)?,
    )?;
    eprintln!("Skill 暂存目录：{}", staging.display());
    let payload = staging.join(PAYLOAD);
    copy_verified(&plan.source, &payload, &plan.tree)?;
    ensure!(
        skill_tree(&payload)? == plan.tree && skill_tree(&plan.source)? == plan.tree,
        "skill changed; no install performed"
    );
    let skills = directory_child(parent, "skills")?;
    let target = skills.join(name);
    ensure!(target == destination, "skill destination changed");
    guard::absent(&target)?;
    fs::rename(&payload, &target)?;
    ensure!(
        skill_tree(&target)? == plan.tree,
        "installed skill verification failed"
    );
    output::json(&serde_json::json!({
        "status":"installed",
        "path":target,
        "libraryRetained":plan.source
    }))
}

fn with_disks(
    root: &Path,
    home_root: Option<&Path>,
    tool: Tool,
    change: bool,
    task: impl FnOnce(&manifest::Disk, &Path, Option<String>) -> Result<()>,
) -> Result<()> {
    let home = storage_scan::home()?;
    let host = profile(None)?;
    let library = open_disk(root)?;
    let second = home_root.map(open_disk).transpose()?;
    let (home_disk, supplied) = second.as_ref().zip(home_root).unwrap_or((&library, root));
    let _library_lock = library.lock(change)?;
    let _home_lock = if home_disk.root != library.root {
        Some(home_disk.lock(change)?)
    } else {
        None
    };
    let _local_lock = if change {
        Some(lock_local(&home)?)
    } else {
        None
    };
    let (tool_home, disk_id) = tool_home(&home, tool, Some((home_disk, supplied)), host)?;
    let parent = skill_parent(&tool_home, tool)?;
    task(&library, &parent, disk_id)
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::List { tool, root } => {
            let home = storage_scan::home()?;
            let disk = root.as_deref().map(open_disk).transpose()?;
            let _lock = disk.as_ref().map(|disk| disk.lock(false)).transpose()?;
            let (tool_home, _) = tool_home(
                &home,
                tool,
                disk.as_ref().zip(root.as_deref()),
                profile(None)?,
            )?;
            local_list(&skill_parent(&tool_home, tool)?)
        }
        Action::Library { root } => {
            let disk = open_disk(&root)?;
            let _lock = disk.lock(false)?;
            library_list(&disk)
        }
        Action::Export {
            root,
            tool,
            name,
            home_disk,
            confirm,
        } => with_disks(
            &root,
            home_disk.as_deref(),
            tool,
            confirm.is_some(),
            |disk, parent, id| export(disk, tool, &name, parent, id, confirm.as_deref()),
        ),
        Action::Install {
            root,
            tool,
            name,
            revision,
            home_disk,
            confirm,
        } => with_disks(
            &root,
            home_disk.as_deref(),
            tool,
            confirm.is_some(),
            |disk, parent, id| {
                install(disk, tool, &name, &revision, parent, id, confirm.as_deref())
            },
        ),
    }
}

pub fn menu() -> Result<()> {
    use crate::menu::{ask, select, yes};
    println!("1 本机 Skills  2 盘上版本库  3 导出指定 Skill  4 安装指定版本");
    let operation = select(4)?;
    if operation == 1 {
        let root = PathBuf::from(ask("输入已登记的 DevDisk 绝对路径")?);
        return run(Action::Library { root });
    }
    println!("1 Codex  2 Pi  3 Claude Code");
    let tool = [Tool::Codex, Tool::Pi, Tool::ClaudeCode][select(3)?];
    if operation == 0 {
        let root = ask("工具主目录在 SSD 上时输入该盘路径，否则回车")?;
        return run(Action::List {
            tool,
            root: (!root.is_empty()).then(|| PathBuf::from(root)),
        });
    }
    let root = PathBuf::from(ask("输入存放 SkillLibrary 的已登记 DevDisk 绝对路径")?);
    let other = ask("若工具主目录在另一个已登记盘上，输入该盘路径，否则回车")?;
    let home_disk = (!other.is_empty()).then(|| PathBuf::from(other));
    let name = ask("输入 Skill 文件夹名称")?;
    let revision = if operation == 3 {
        ask("输入完整 revision 摘要")?
    } else {
        String::new()
    };
    let action = |confirm| {
        if operation == 2 {
            Action::Export {
                root: root.clone(),
                tool,
                name: name.clone(),
                home_disk: home_disk.clone(),
                confirm,
            }
        } else {
            Action::Install {
                root: root.clone(),
                tool,
                name: name.clone(),
                revision: revision.clone(),
                home_disk: home_disk.clone(),
                confirm,
            }
        }
    };
    run(action(None))?;
    if yes("已检查可信内容并退出 AI 工具，确认继续？[y/N]")? {
        let token = ask("输入 confirmation（回车取消）")?;
        if !token.is_empty() {
            run(action(Some(token)))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(path: &Path) {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("SKILL.md"), b"---\nname: sample\n---\nTest skill").unwrap();
        fs::write(path.join("helper.txt"), b"example").unwrap();
    }

    fn token(plan: &Plan) -> String {
        format!("{:x}", Sha256::digest(serde_json::to_vec(plan).unwrap()))
    }

    #[test]
    fn export_install_revision_and_reject_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let home = guard::directory(tmp.path()).unwrap();
        let disk = manifest::Disk::init(&home.join("disk"), manifest::Role::Simulation).unwrap();
        let codex = home.join("codex");
        let claude = home.join("claude");
        fs::create_dir(&claude).unwrap();
        let source = codex.join("skills/sample");
        sample(&source);
        let data = skill_tree(&source).unwrap();
        let revision = data.sha256.clone();
        let package = disk.root.join(LIBRARY).join("sample").join(&revision);
        let plan = Plan {
            operation: "export",
            library_disk_id: disk.marker.disk_id.clone(),
            home_disk_id: None,
            tool: "codex",
            name: "sample".into(),
            revision: revision.clone(),
            source: source.clone(),
            destination: package.clone(),
            existing: false,
            tree: data,
        };
        export(&disk, Tool::Codex, "sample", &codex, None, None).unwrap();
        assert!(!package.exists());
        export(
            &disk,
            Tool::Codex,
            "sample",
            &codex,
            None,
            Some(&token(&plan)),
        )
        .unwrap();
        let (payload, manifest) = verified_package(&disk, "sample", &revision).unwrap();
        let target = claude.join("skills/sample");
        let plan = Plan {
            operation: "install",
            library_disk_id: disk.marker.disk_id.clone(),
            home_disk_id: None,
            tool: "claude_code",
            name: "sample".into(),
            revision: revision.clone(),
            source: payload.clone(),
            destination: target.clone(),
            existing: false,
            tree: manifest.tree,
        };
        install(
            &disk,
            Tool::ClaudeCode,
            "sample",
            &revision,
            &claude,
            None,
            Some(&token(&plan)),
        )
        .unwrap();
        assert_eq!(skill_tree(&target).unwrap(), skill_tree(&source).unwrap());
        assert!(install(
            &disk,
            Tool::ClaudeCode,
            "sample",
            &revision,
            &claude,
            None,
            None
        )
        .is_err());
        fs::write(payload.join("helper.txt"), b"tampered").unwrap();
        assert!(verified_package(&disk, "sample", &revision).is_err());
    }

    #[test]
    fn registered_linked_tool_home_is_resolved_without_following_unknown_links() {
        let tmp = tempfile::tempdir().unwrap();
        let root = guard::directory(tmp.path()).unwrap();
        let home = root.join("home");
        fs::create_dir(&home).unwrap();
        let disk = manifest::Disk::init(&root.join("disk"), manifest::Role::Simulation).unwrap();
        let target = disk.root.join("DevMac/mac-arm64/AI/Codex/Home");
        fs::create_dir_all(&target).unwrap();
        let local = home.join(".codex");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &local).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(crate::session::exported(&target), &local).unwrap();
        assert!(tool_home(&home, Tool::Codex, None, "mac-arm64").is_err());
        let (path, identity) =
            tool_home(&home, Tool::Codex, Some((&disk, &disk.root)), "mac-arm64").unwrap();
        assert_eq!(path, target);
        assert_eq!(identity.as_deref(), Some(disk.marker.disk_id.as_str()));
    }

    #[test]
    fn private_names_and_path_traversal_are_blocked() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("sample");
        sample(&source);
        fs::write(source.join(".env"), b"fake-test").unwrap();
        assert!(skill_tree(&source).is_err());
        for name in ["../bad", "CON", "skill/name", ".hidden", "name.", "COM1"] {
            assert!(!safe_name(name));
        }
        assert!(safe_name("my-skill_1"));
        assert!(!valid_revision("../bad"));
    }
}
