use crate::{
    disk, guard,
    manifest::{Disk, Role},
    output, sdk,
};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub fn host_profile() -> Option<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => Some("mac-arm64"),
        ("macos", "x86_64") => Some("mac-x64"),
        ("windows", "x86_64") => Some("windows-x64"),
        _ => None,
    }
}

pub fn profile<'a>(disk: &Disk, requested: Option<&'a str>) -> Result<&'a str> {
    let simulator = disk.marker.role == Role::Simulation;
    let name = requested
        .or(host_profile())
        .or(if simulator { Some("mac-arm64") } else { None })
        .context("unsupported host, try simulate")?;
    ensure!(
        simulator || Some(name) == host_profile(),
        "profile override is only available on a simulator"
    );
    Ok(name)
}

// Rust canonicalizes Windows paths into the verbatim namespace. Keep that
// form for safety checks. Java and other child tools expect DOS or UNC paths.
pub(crate) fn exported(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(value) = path.to_str() {
        if let Some(share) = value.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{share}"));
        }
        if let Some(drive) = value.strip_prefix(r"\\?\") {
            if drive.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(drive);
            }
        }
    }
    path.to_owned()
}

#[derive(Serialize, Debug)]
pub struct Environment {
    disk_id: String,
    pub profile: String,
    pub directory: PathBuf,
    variables: BTreeMap<&'static str, PathBuf>,
    path_prepend: Vec<PathBuf>,
    sdk_versions: sdk::Versions,
}
impl Environment {
    pub fn read(disk: &Disk, requested: Option<&str>) -> Result<Self> {
        Self::with_pins(disk, requested, &[])
    }

    pub fn with_pins(disk: &Disk, requested: Option<&str>, pins: &[sdk::Pin]) -> Result<Self> {
        let name = profile(disk, requested)?;
        let directory = disk.profile(name)?;
        let mut variables = BTreeMap::new();
        for (key, rel) in [
            ("DEVDISK_HOME", ""),
            ("DEVDISK_PROJECTS", "Projects"),
            ("DEVDISK_APPS", "Apps"),
            ("DEVDISK_TEMPLATES", "Templates"),
            ("CARGO_TARGET_DIR", "Cache/cargo-target"),
            ("PIP_CACHE_DIR", "Cache/pip"),
            ("NPM_CONFIG_CACHE", "Cache/npm"),
            ("PUB_CACHE", "Cache/pub"),
            ("GRADLE_USER_HOME", "Cache/gradle"),
        ] {
            let path = directory.join(rel);
            if path.try_exists()? {
                guard::checked(&directory, Path::new(rel))?;
            }
            variables.insert(key, exported(&path));
        }
        let mut path_prepend = Vec::new();
        let sdks = sdk::resolve(disk, name, &directory.join("SDK"), pins)?;
        for (tool, base, bin) in sdks.paths {
            if let Some(key) = tool.variable() {
                variables.insert(key, exported(&base));
            }
            path_prepend.push(exported(&bin));
            if name == "windows-x64"
                && tool == sdk::Tool::Python
                && base.join("Scripts").try_exists()?
            {
                guard::directory(&base.join("Scripts"))?;
                path_prepend.push(exported(&base.join("Scripts")));
            }
        }
        let cli = directory.join("SDK/cli");
        if cli.try_exists()? {
            guard::directory(&cli)?;
            let bin = guard::directory(&cli.join("bin"))?;
            path_prepend.push(exported(&bin));
        }
        Ok(Self {
            disk_id: disk.marker.disk_id.clone(),
            profile: name.into(),
            directory,
            variables,
            path_prepend,
            sdk_versions: sdks.selected,
        })
    }
    fn command(&self, args: &[OsString]) -> Result<Command> {
        let mut command = if let Some(exe) = args.first() {
            let mut cmd = Command::new(exe);
            cmd.args(&args[1..]);
            cmd
        } else {
            shell()
        };
        let existing = env::var_os("PATH").unwrap_or_default();
        let path = env::join_paths(
            self.path_prepend
                .iter()
                .cloned()
                .chain(env::split_paths(&existing)),
        )?;
        command
            .envs(&self.variables)
            .env("PATH", path)
            .env("DEVDISK_PROFILE", &self.profile)
            .current_dir(exported(&self.directory.join("Projects")));
        Ok(command)
    }
}

fn shell() -> Command {
    let mut command;
    if cfg!(windows) {
        command = Command::new(disk::powershell_path());
        command.args(["-NoLogo", "-NoProfile"]);
    } else if cfg!(target_os = "macos") {
        command = Command::new("/bin/zsh");
        command.arg("-f");
    } else {
        command = Command::new("/bin/sh")
    }
    command
}

pub fn run(disk: &Disk, args: &[OsString], confirm: bool) -> Result<()> {
    run_with_pins(disk, args, confirm, &[])
}

pub fn run_with_pins(
    disk: &Disk,
    args: &[OsString],
    confirm: bool,
    pins: &[sdk::Pin],
) -> Result<()> {
    let _lease = disk.lock(false)?;
    let environment = Environment::with_pins(disk, None, pins)?;
    if !confirm {
        return output::json(&environment);
    }
    let result = environment.command(args)?.status()?;
    ensure!(result.success(), "child process ended with {result}");
    Ok(())
}

pub fn watch(root: Option<&Path>, once: bool) -> Result<()> {
    ensure!(
        once || io::stdin().is_terminal(),
        "interactive terminal required for activation"
    );
    let mut known = HashSet::new();
    loop {
        let candidates = disk::candidates(root);
        if once {
            return output::json(&candidates);
        }
        let mut present = HashSet::new();
        for disk in candidates {
            let key = (disk.root.clone(), disk.marker.disk_id.clone());
            present.insert(key.clone());
            if known.contains(&key) {
                continue;
            }
            if disk.marker.role == Role::Shared {
                continue;
            }
            let env = match Environment::read(&disk, None) {
                Ok(env) => env,
                Err(error) => {
                    eprintln!("无法启用开发盘 {:?}，{error:#}", disk.root);
                    continue;
                }
            };
            println!(
                "检测到开发盘 {:?} · {} · {}",
                disk.root, env.profile, env.disk_id
            );
            print!("仅信任自己的硬盘。启动独立开发终端并启用盘上工具？[y/N] ");
            io::stdout().flush()?;
            let mut line = String::new();
            if io::stdin().read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line.trim().eq_ignore_ascii_case("y") {
                // lock checks the marker again after the user has responded.
                if let Err(err) = run(&disk, &[], true) {
                    eprintln!("{err:#}")
                }
            }
        }
        known = present;
        std::thread::sleep(Duration::from_secs(3));
    }
}

fn valid_remote(url: &str) -> bool {
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "?#\\%".contains(c))
    {
        return false;
    }
    let pair = if let Some(rest) = url.strip_prefix("https://") {
        rest.split_once('/')
    } else if let Some(rest) = url.strip_prefix("git@") {
        rest.split_once(':')
    } else {
        None
    };
    pair.is_some_and(|(host, path)| {
        !host.is_empty()
            && !host.starts_with('-')
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
            && path.contains('/')
            && path
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('@'))
    })
}

pub fn clone_project(disk: &Disk, url: &str, name: &str, confirm: bool) -> Result<()> {
    ensure!(valid_remote(url),"use a GitHub/GitLab https://host/group/repo.git or git@host:group/repo.git URL without embedded tokens");
    if name.is_empty()
        || name.starts_with(['-', '.'])
        || name.ends_with('.')
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.".contains(c))
    {
        bail!("invalid project name");
    }
    let _lease = disk.lock(false)?;
    let folder = Environment::read(disk, None)?
        .directory
        .join("Projects")
        .join(name);
    guard::absent(&folder)?;
    if !confirm {
        return output::json(&serde_json::json!({"remote":url,"destination":folder}));
    }
    let result = Command::new("git")
        .args(["clone", "--", url])
        .arg(folder)
        .status()?;
    ensure!(
        result.success(),
        "git clone failed, inspect the destination before retrying"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator;
    #[cfg(windows)]
    #[test]
    fn java_and_path_receive_regular_windows_names() {
        for (path, expected) in [
            (r"\\?\E:\Dev Disk\SDK", r"E:\Dev Disk\SDK"),
            (r"\\?\UNC\server\share\SDK", r"\\server\share\SDK"),
            (r"E:\Java", r"E:\Java"),
        ] {
            assert_eq!(exported(Path::new(path)), Path::new(expected));
        }
    }

    #[test]
    fn different_profiles_and_child_only_environment() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = simulator::create(tmp.path()).unwrap();
        let home = disk.profile("mac-arm64").unwrap();
        std::fs::create_dir_all(home.join("SDK/jdk/bin")).unwrap();
        let arm = Environment::read(&disk, Some("mac-arm64")).unwrap();
        assert!(arm.variables.contains_key("JAVA_HOME"));
        for profile in ["mac-x64", "windows-x64"] {
            let other = Environment::read(&disk, Some(profile)).unwrap();
            assert_ne!(other.directory, arm.directory);
            assert!(!other.variables.contains_key("JAVA_HOME"));
        }
        let old = env::var_os("DEVDISK_HOME");
        let command = arm.command(&[]).unwrap();
        assert!(command.get_envs().any(|(k, _)| k == "DEVDISK_HOME"));
        assert_eq!(old, env::var_os("DEVDISK_HOME"));
        assert!(Environment::read(&disk, Some("../Shared")).is_err());
    }
    #[test]
    fn git_remote_does_not_accept_tokens_or_options() {
        for url in [
            "https://github.com/a/b.git",
            "git@gitlab.example.org:a/b.git",
        ] {
            assert!(valid_remote(url))
        }
        for url in [
            "--upload-pack=x",
            "file:///tmp/a",
            "https://abc:x@host/a/b",
            "https://host/a/b?token=x",
            "git@-o:test/name",
        ] {
            assert!(!valid_remote(url))
        }
    }
}
