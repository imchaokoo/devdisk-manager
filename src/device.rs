use std::env;
use std::process::Command;

#[derive(Debug, serde::Serialize)]
pub struct DeviceInfo {
    pub os: String,
    pub architecture: String,
    pub hostname: String,
    pub os_version: String,
}

pub fn detect() -> DeviceInfo {
    DeviceInfo {
        os: env::consts::OS.to_string(),
        architecture: env::consts::ARCH.to_string(),
        hostname: env::var("HOSTNAME")
            .or_else(|_| env::var("COMPUTERNAME"))
            .or_else(|_| command_output("hostname", &[]))
            .unwrap_or_else(|_| "unknown".to_string()),
        os_version: os_version(),
    }
}

fn os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        return command_output("sw_vers", &["-productVersion"])
            .unwrap_or_else(|_| "unknown".into());
    }
    #[cfg(target_os = "windows")]
    {
        return command_output("cmd.exe", &["/D", "/C", "ver"])
            .unwrap_or_else(|_| "unknown".into());
    }
    #[cfg(target_os = "linux")]
    {
        return command_output("uname", &["-r"]).unwrap_or_else(|_| "unknown".into());
    }
    #[allow(unreachable_code)]
    "unknown".into()
}

fn command_output(program: &str, args: &[&str]) -> Result<String, std::io::Error> {
    let output = Command::new(program).args(args).output()?;
    if !output.status.success() {
        return Err(std::io::Error::other("command returned non-zero"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
