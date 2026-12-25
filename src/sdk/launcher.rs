//! Read only platform headers. Never invoke a launcher while inspecting an SDK.
use super::Tool;
use crate::guard;
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const ARM64: u32 = 0x0100_000c;
const X64: u32 = 0x0100_0007;
const MACH64: u32 = 0xfeed_facf;

fn mac_slice(f: &mut fs::File, offset: u64, cpu: u32) -> Result<()> {
    f.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; 32];
    f.read_exact(&mut bytes)?;
    ensure!(
        bytes[..4] == MACH64.to_le_bytes()
            && bytes[4..8] == cpu.to_le_bytes()
            && bytes[12..16] == 2u32.to_le_bytes(),
        "incompatible Mach-O executable"
    );
    Ok(())
}

fn check_header(path: &Path, profile: &str) -> Result<&'static str> {
    let mut file = fs::File::open(path)?;
    let mut header = [0; 8];
    file.read_exact(&mut header)?;
    if profile == "windows-x64" {
        if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("cmd" | "bat")
        ) {
            return Ok("script");
        }
        ensure!(header.starts_with(b"MZ"), "expected Windows executable");
        let mut offset = [0; 4];
        file.seek(SeekFrom::Start(60))?;
        file.read_exact(&mut offset)?;
        file.seek(SeekFrom::Start(u32::from_le_bytes(offset).into()))?;
        let mut machine = [0; 6];
        file.read_exact(&mut machine)?;
        ensure!(machine == *b"PE\0\0\x64\x86", "expected Windows x64 PE");
        return Ok("windows-x64");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            file.metadata()?.permissions().mode() & 0o111 != 0,
            "missing executable permission"
        );
    }
    if header.starts_with(b"#!") {
        return Ok("script");
    }
    let cpu = match profile {
        "mac-arm64" => ARM64,
        "mac-x64" => X64,
        _ => bail!("unknown platform"),
    };
    if header[..4] == MACH64.to_le_bytes() {
        mac_slice(&mut file, 0, cpu)?;
        return Ok("mach-o");
    }
    let wide = match u32::from_be_bytes(header[..4].try_into()?) {
        0xcafe_babe => false,
        0xcafe_babf => true,
        _ => bail!("expected a macOS executable or script"),
    };
    let count = u32::from_be_bytes(header[4..8].try_into()?);
    ensure!((1..=64).contains(&count), "invalid universal header");
    let mut row = [0; 32];
    for _ in 0..count {
        file.read_exact(&mut row[..if wide { 32 } else { 20 }])?;
        if row[..4] == cpu.to_be_bytes() {
            let offset = if wide {
                u64::from_be_bytes(row[8..16].try_into()?)
            } else {
                u32::from_be_bytes(row[8..12].try_into()?).into()
            };
            mac_slice(&mut file, offset, cpu)?;
            return Ok("universal");
        }
    }
    bail!("no matching architecture for {profile}")
}

pub fn bin(root: &Path, tool: Tool, profile: &str) -> PathBuf {
    if profile == "windows-x64" && matches!(tool, Tool::Node | Tool::Python) {
        root.to_owned()
    } else {
        root.join("bin")
    }
}

fn check_file(root: &Path, path: &Path, profile: &str) -> Result<&'static str> {
    let actual = path.canonicalize()?;
    ensure!(
        actual.starts_with(root) && actual.is_file(),
        "launcher outside the SDK"
    );
    check_header(&actual, profile).with_context(|| format!("invalid launcher {}", path.display()))
}

pub fn inspect(root: &Path, tool: Tool, profile: &str) -> Result<&'static str> {
    let root = guard::directory(root)?;
    let bin = guard::directory(&bin(&root, tool, profile))?;
    let win = profile == "windows-x64";
    let entry = match (tool, win) {
        (Tool::Jdk, true) => "java.exe",
        (Tool::Jdk, false) => "java",
        (Tool::Maven, true) => "mvn.cmd",
        (Tool::Maven, false) => "mvn",
        (Tool::Gradle, true) => "gradle.bat",
        (Tool::Gradle, false) => "gradle",
        (Tool::Node, true) => "node.exe",
        (Tool::Node, false) => "node",
        (Tool::Python, true) => "python.exe",
        (Tool::Python, false) if bin.join("python3").try_exists()? => "python3",
        (Tool::Python, false) => "python",
        (Tool::Rust, true) => "rustc.exe",
        (Tool::Rust, false) => "rustc",
        (Tool::Flutter, true) => "flutter.bat",
        (Tool::Flutter, false) => "flutter",
    };
    let kind = check_file(&root, &bin.join(entry), profile)?;
    let companion = match tool {
        Tool::Jdk => Some(if win { "javac.exe" } else { "javac" }),
        Tool::Rust => Some(if win { "cargo.exe" } else { "cargo" }),
        _ => None,
    };
    if let Some(name) = companion {
        check_file(&root, &bin.join(name), profile)?;
    }
    if tool == Tool::Flutter {
        let dart = if win { "dart.exe" } else { "dart" };
        let path = bin.join("cache/dart-sdk/bin").join(dart);
        if path.try_exists()? {
            check_file(&root, &path, profile)?;
        }
    }
    Ok(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice(cpu: u32) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[..4].copy_from_slice(&MACH64.to_le_bytes());
        bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
        bytes[12..16].copy_from_slice(&2u32.to_le_bytes());
        bytes
    }

    #[test]
    fn thin_and_fat_macos_headers_must_match_the_requested_cpu() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("node");
        fs::write(&file, slice(ARM64)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(check_header(&file, "mac-arm64").is_ok());
        assert!(check_header(&file, "mac-x64").is_err());
        assert!(check_header(&file, "windows-x64").is_err());
        let mut bytes = [0; 112];
        bytes[..4].copy_from_slice(&0xcafe_babeu32.to_be_bytes());
        bytes[4..8].copy_from_slice(&2u32.to_be_bytes());
        for (pos, cpu, offset) in [(8, X64, 48usize), (28, ARM64, 80)] {
            bytes[pos..pos + 4].copy_from_slice(&cpu.to_be_bytes());
            bytes[pos + 8..pos + 12].copy_from_slice(&(offset as u32).to_be_bytes());
            bytes[offset..offset + 32].copy_from_slice(&slice(cpu));
        }
        fs::write(&file, bytes).unwrap();
        for profile in ["mac-x64", "mac-arm64"] {
            assert_eq!(check_header(&file, profile).unwrap(), "universal");
        }
        fs::write(&file, &bytes[..80]).unwrap();
        assert!(check_header(&file, "mac-arm64").is_err());
    }
}
