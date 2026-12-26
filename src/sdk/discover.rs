//! Read a small set of common SDK locations. Never run package managers or
//! infer that an installed tool can be copied just because it is detected.
use super::{launcher, Tool};
use crate::{scanner, session, storage_scan};
use anyhow::Result;
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

fn children(root: &Path, prefix: &str) -> Vec<PathBuf> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path())
        .collect()
}

fn roots(home: &Path, tool: Tool) -> Vec<PathBuf> {
    match tool {
        Tool::Jdk => children(&home.join("Library/Java/JavaVirtualMachines"), ""),
        Tool::Maven => children(&home.join(".sdkman/candidates/maven"), ""),
        Tool::Gradle => children(&home.join(".sdkman/candidates/gradle"), ""),
        Tool::Flutter => children(&home.join("development"), "flutter"),
        Tool::Node => children(&home.join(".nvm/versions/node"), ""),
        Tool::Python => children(&home.join("AppData/Local/Programs/Python"), "Python"),
        Tool::Rust => children(&home.join(".rustup/toolchains"), ""),
    }
}

fn from_path(tool: Tool) -> Option<PathBuf> {
    let command = match tool {
        Tool::Jdk => "javac",
        Tool::Maven => "mvn",
        Tool::Python if !cfg!(windows) => "python3",
        Tool::Rust => "rustc",
        _ => tool.name(),
    };
    let path = PathBuf::from(scanner::find_command(command)?);
    let path = path.canonicalize().ok()?;
    let bin = path.parent()?;
    if cfg!(windows) && matches!(tool, Tool::Node | Tool::Python) {
        return Some(bin.to_owned());
    }
    if bin.file_name()? != "bin" {
        return None;
    }
    Some(bin.parent()?.to_owned())
}

pub fn candidates(tool: Tool) -> Result<BTreeSet<PathBuf>> {
    let home = storage_scan::home()?;
    let mut paths = roots(&home, tool);
    if let Some(key) = tool.variable() {
        paths.extend(env::var_os(key).map(PathBuf::from));
    }
    paths.extend(from_path(tool));
    if tool == Tool::Jdk {
        paths.extend(children(&home.join(".sdkman/candidates/java"), ""));
        if cfg!(target_os = "macos") {
            paths.extend(children(Path::new("/Library/Java/JavaVirtualMachines"), ""));
        }
        if cfg!(windows) {
            if let Some(base) = env::var_os("ProgramFiles").map(PathBuf::from) {
                paths.extend(children(&base.join("Java"), ""));
                paths.extend(children(&base.join("Eclipse Adoptium"), ""));
            }
        }
    }
    if cfg!(target_os = "macos") {
        for root in ["/opt/homebrew/opt", "/usr/local/opt"] {
            paths.push(Path::new(root).join(tool.name()).join("libexec"));
        }
    }
    let mut found = BTreeSet::new();
    for path in paths {
        if !path.is_absolute() {
            continue;
        }
        let Ok(mut root) = path.canonicalize() else {
            continue;
        };
        if tool == Tool::Jdk && root.join("Contents/Home").is_dir() {
            root = root.join("Contents/Home");
        }
        if !super::import::standalone(&root, &home) {
            continue;
        }
        let profile = session::host_profile().unwrap_or("mac-arm64");
        if launcher::inspect(&root, tool, profile).is_ok() {
            found.insert(root);
        }
    }
    Ok(found)
}
