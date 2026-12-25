use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct SoftwareInfo {
    pub name: &'static str,
    pub category: &'static str,
    pub executable: String,
    pub version: Option<String>,
    pub installed: bool,
}

const TOOLS: &[(&str, &str, &[&str], &[&str])] = &[
    ("Git","Version control",&["git"],&["--version"]),
    ("Java","JVM",&["java"],&["-version"]),
    ("Maven","Build tool",&["mvn"],&["-version"]),
    ("Gradle","Build tool",&["gradle"],&["--version"]),
    ("Node.js","Runtime",&["node"],&["--version"]),
    ("npm","Package manager",&["npm"],&["--version"]),
    ("pnpm","Package manager",&["pnpm"],&["--version"]),
    ("Python","Runtime",&["python","python3"],&["--version"]),
    ("pip","Package manager",&["pip","pip3"],&["--version"]),
    ("Rust","Language toolchain",&["rustc"],&["--version"]),
    ("Cargo","Build tool",&["cargo"],&["--version"]),
    ("Flutter","Mobile SDK",&["flutter"],&["--version"]),
    ("Dart","Language toolchain",&["dart"],&["--version"]),
    ("Docker","Container platform",&["docker"],&["--version"]),
    ("kubectl","Container platform",&["kubectl"],&["version","--client"]),
    ("VS Code","IDE",&["code"],&["--version"]),
    ("IntelliJ IDEA","IDE",&["idea"],&["--version"]),
    ("Codex","AI CLI",&["codex"],&["--version"]),
    ("Claude Code","AI CLI",&["claude"],&["--version"]),
    ("Pi","AI CLI",&["pi"],&["--version"]),
    ("Xcode","Apple IDE",&["xcodebuild"],&["-version"]),
    ("PostgreSQL","Database",&["psql"],&["--version"]),
    ("MySQL","Database",&["mysql"],&["--version"]),
    ("GitHub CLI","GitHub CLI",&["gh"],&["--version"]),
];

pub fn scan() -> Vec<SoftwareInfo> {
    TOOLS.iter().map(|(name, category, commands, version_args)| {
        let found = commands.iter().find_map(|command| find_command(command).map(|path| (*command, path)));
        let executable = found.as_ref().map(|(_, path)| path.clone()).unwrap_or_default();
        let version = found.as_ref().and_then(|(_, path)| command_version(path, version_args));
        SoftwareInfo { name, category, installed: found.is_some(), executable, version }
    }).collect()
}

fn command_version(executable: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(executable).args(args).output().ok()?;
    let text = if output.stdout.is_empty() { &output.stderr } else { &output.stdout };
    let first = String::from_utf8_lossy(text).lines().next()?.trim().to_string();
    if first.is_empty() { None } else { Some(first) }
}

fn find_command(command: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path).find_map(|dir| {
        candidate_paths(&dir, command).into_iter().find(|path| is_executable_candidate(path))
            .map(|path| path.to_string_lossy().into_owned())
    })
}

fn candidate_paths(dir: &Path, command: &str) -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut paths = vec![dir.join(command)];
        for ext in extensions.split(';') { paths.push(dir.join(format!("{command}{ext}"))); }
        paths
    }
    #[cfg(not(target_os = "windows"))]
    { vec![dir.join(command)] }
}

fn is_executable_candidate(path: &Path) -> bool {
    #[cfg(target_os = "windows")]
    { path.is_file() }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    { path.is_file() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn candidate_path_is_built() {
        assert!(!candidate_paths(Path::new("/tools"), "cargo").is_empty());
    }
    #[test]
    fn python_and_pip_have_fallback_names() {
        assert_eq!(TOOLS.iter().find(|x| x.0 == "Python").unwrap().2, &["python", "python3"]);
        assert_eq!(TOOLS.iter().find(|x| x.0 == "pip").unwrap().2, &["pip", "pip3"]);
    }
}
