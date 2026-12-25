//! Inventory never starts the IDE, copies executable plugins or follows links.
use super::{child, product, Product};
use crate::{guard, output};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) type Plugins = BTreeMap<String, BTreeSet<String>>;

fn id_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

fn extension(id: &str, version: &str) -> bool {
    let Some((publisher, name)) = id.split_once('.') else {
        return false;
    };
    id_part(publisher)
        && id_part(name)
        && version.len() <= 64
        && version.split('.').count() == 3
        && version
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(Deserialize)]
struct Package {
    publisher: String,
    name: String,
    version: String,
}

fn package(path: &Path) -> Result<(String, String)> {
    guard::directory(path)?;
    let p: Package =
        serde_json::from_slice(&guard::small_file(&path.join("package.json"), 2 << 20)?)?;
    Ok((format!("{}.{}", p.publisher, p.name), p.version))
}

pub(super) fn inspect(home: &Path, dir: &Path, profile: &str) -> Result<(Plugins, usize)> {
    let vscode = product(profile)? == Product::Code;
    let source = if vscode {
        child(home, ".vscode/extensions")?
    } else if cfg!(any(windows, target_os = "macos")) {
        child(dir, "plugins")?
    } else {
        child(home, &format!(".local/share/JetBrains/{profile}"))?
    };
    let mut plugins = Plugins::new();
    let mut skipped = 0;
    let Some(root) = source else {
        return Ok((plugins, 0));
    };
    // Prefer the default profile's index. Old extension folders may linger.
    let index = root.join("extensions.json");
    if vscode && index.try_exists()? {
        let items: Vec<Value> = serde_json::from_slice(&guard::small_file(&index, 4 << 20)?)?;
        for item in items {
            let id = item["identifier"]["id"].as_str().unwrap_or_default();
            let version = item["version"].as_str().unwrap_or_default();
            if extension(id, version) {
                plugins
                    .entry(id.to_ascii_lowercase())
                    .or_default()
                    .insert(version.to_owned());
            } else {
                skipped += 1;
            }
        }
    } else {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let meta = fs::symlink_metadata(entry.path())?;
            if guard::linked(&meta) || !meta.is_dir() {
                skipped += 1;
                continue;
            }
            if vscode {
                match package(&entry.path()) {
                    Ok((id, version)) if extension(&id, &version) => {
                        plugins
                            .entry(id.to_ascii_lowercase())
                            .or_default()
                            .insert(version);
                    }
                    _ => skipped += 1,
                }
            } else if super::component(&name) {
                // A JetBrains plugin directory is not a Marketplace ID.
                plugins.entry(name).or_default();
            } else {
                skipped += 1;
            }
        }
    }
    Ok((plugins, skipped))
}

pub(super) fn compare(source: &Plugins, local: &Plugins) -> Value {
    let mut missing = Plugins::new();
    let mut different = BTreeMap::new();
    for (id, versions) in source {
        match local.get(id) {
            None => {
                missing.insert(id.clone(), versions.clone());
            }
            Some(current) if current != versions => {
                different.insert(id, json!({"snapshot":versions,"local":current}));
            }
            _ => {}
        }
    }
    let extra: Vec<_> = local
        .keys()
        .filter(|id| !source.contains_key(*id))
        .collect();
    json!({"missing":missing,"different":different,"localOnly":extra})
}

fn launcher(home: &Path) -> Result<PathBuf> {
    let paths = if cfg!(target_os = "macos") {
        let rel = "Visual Studio Code.app/Contents/Resources/app/bin/code";
        vec![
            Path::new("/Applications").join(rel),
            home.join("Applications").join(rel),
        ]
    } else if cfg!(windows) {
        let mut paths = vec![home.join("AppData/Local/Programs/Microsoft VS Code/bin/code.cmd")];
        if let Some(base) = std::env::var_os("ProgramFiles") {
            paths.push(PathBuf::from(base).join("Microsoft VS Code/bin/code.cmd"));
        }
        paths
    } else {
        vec![PathBuf::from("/usr/bin/code")]
    };
    paths
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .context("未找到本机 VS Code，请在扩展页面手动核对安装")
}

pub(super) fn install(
    home: &Path,
    plugins: &Plugins,
    local: &Plugins,
    spec: &str,
    confirm: bool,
) -> Result<()> {
    let (id, version) = spec
        .split_once('@')
        .context("expected publisher.name@1.2.3")?;
    ensure!(
        extension(id, version)
            && plugins
                .get(id)
                .is_some_and(|versions| versions.contains(version)),
        "choose one exact VS Code extension from this snapshot"
    );
    ensure!(
        !local.contains_key(id),
        "extension already present, manage updates in VS Code"
    );
    let cli = launcher(home);
    if !confirm {
        return output::json(&json!({
            "launcher":cli.ok(), "install":spec, "download":false,
            "note":"仅在信任发布者时确认。将调用本机 VS Code 联网安装，该操作不会随配置回滚。"
        }));
    }
    let cli = cli?;
    let result = Command::new(cli)
        .current_dir(home)
        .args(["--install-extension", spec])
        .status()?;
    ensure!(result.success(), "VS Code installation failed: {result}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pinned_valid_identifiers_are_accepted() {
        assert!(extension("redhat.java", "1.20.0"));
        assert!(!extension("bad/name.demo", "1.2.3"));
        assert!(!extension("--flag.opt", "1.2.3"));
        assert!(!extension("x.y", "1.2.3 && whoami"));
        assert!(!extension("a.b", "1.2."));
    }
}
