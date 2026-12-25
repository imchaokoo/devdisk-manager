use std::process::Command;

#[derive(Debug)]
pub struct SoftwareInfo { pub name: &'static str, pub executable: String, pub installed: bool }

const TOOLS: &[(&str, &str)] = &[
    ("git","git"),("java","java"),("maven","mvn"),("gradle","gradle"),
    ("node","node"),("npm","npm"),("python","python3"),("rustc","rustc"),
    ("cargo","cargo"),("flutter","flutter"),("docker","docker"),("code","code"),
    ("codex","codex"),("claude","claude"),("pi","pi"),
];

pub fn scan() -> Vec<SoftwareInfo> {
    TOOLS.iter().map(|(name, command)| {
        let executable = find_command(command).unwrap_or_default();
        SoftwareInfo { name, installed: !executable.is_empty(), executable }
    }).collect()
}

fn find_command(command: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    let finder = "where";
    #[cfg(not(target_os = "windows"))]
    let finder = "which";
    let output = Command::new(finder).arg(command).output().ok()?;
    if !output.status.success() { return None; }
    output.stdout.split(|byte| *byte == b'\n').next()
        .map(|line| String::from_utf8_lossy(line).trim().to_string())
        .filter(|path| !path.is_empty())
}
