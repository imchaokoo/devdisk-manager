use crate::guard;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MARKER: &str = "devdisk.json";
const PRODUCT: &str = "DevDisk Manager";
#[derive(Debug, Deserialize, Serialize, Clone, Copy, Eq, PartialEq, clap::ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Combined,
    Mac,
    Windows,
    Shared,
    #[value(skip)]
    Simulation,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Layout {
    mac: String,
    windows: String,
    shared: String,
    manifests: String,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            mac: "DevMac".into(),
            windows: "DevWin".into(),
            shared: "Shared".into(),
            manifests: "Manifests".into(),
        }
    }
}
#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Marker {
    schema_version: u32,
    product: String,
    pub disk_id: String,
    #[serde(default)]
    pub role: Role,
    layout: Layout,
}

#[derive(Debug, Serialize)]
pub struct Disk {
    pub root: PathBuf,
    pub marker: Marker,
}

pub fn profile_path(root: &Path, profile: &str) -> Result<PathBuf> {
    let base = match profile {
        "mac-arm64" | "mac-x64" => "DevMac",
        "windows-x64" => "DevWin",
        _ => bail!("unsupported development host"),
    };
    Ok(root.join(base).join(profile))
}

pub fn nonce() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}
impl Role {
    fn roots(self) -> &'static [&'static str] {
        match self {
            Self::Combined | Self::Simulation => &["DevMac", "DevWin", "Shared", "Manifests"],
            Self::Mac => &["DevMac", "Manifests"],
            Self::Windows => &["DevWin", "Manifests"],
            Self::Shared => &["Shared", "Manifests"],
        }
    }
    pub fn supports(self, profile: &str) -> bool {
        match self {
            Self::Mac => profile.starts_with("mac-"),
            Self::Windows => profile == "windows-x64",
            Self::Shared => false,
            Self::Combined | Self::Simulation => true,
        }
    }
}

impl Disk {
    pub fn init(path: &Path, role: Role) -> Result<Self> {
        if !path.try_exists()? {
            fs::create_dir(path).context("parent must already exist")?;
        }
        let root = guard::directory(path)?;
        if fs::read_dir(&root)?.next().is_some() {
            let found =
                Self::open(&root).context("refusing to initialize a non-empty directory")?;
            ensure!(
                found.marker.role == role,
                "different role, existing layout was left intact"
            );
            return Ok(found);
        }
        for dir in role.roots() {
            fs::create_dir(root.join(dir))?;
        }
        for (folder, profiles) in [
            ("DevMac", &["mac-arm64", "mac-x64"][..]),
            ("DevWin", &["windows-x64"][..]),
        ] {
            if !role.roots().contains(&folder) {
                continue;
            }
            for profile in profiles {
                let dir = root.join(folder).join(profile);
                fs::create_dir(&dir)?;
                for name in ["Projects", "Apps", "SDK", "Cache", "Imports", "Templates"] {
                    fs::create_dir(dir.join(name))?;
                }
            }
        }
        if role.roots().contains(&"Shared") {
            for name in ["Documents", "Models", "Transfers"] {
                fs::create_dir(root.join("Shared").join(name))?;
            }
        }
        let marker = Marker {
            schema_version: 1,
            product: PRODUCT.into(),
            disk_id: format!("devdisk-{}", nonce()),
            role,
            layout: Layout::default(),
        };
        // The marker is the last write, so discovery never activates a half-created disk.
        guard::new_file(&root.join(MARKER), &serde_json::to_vec_pretty(&marker)?)?;
        Self::open(&root)
    }

    pub fn open(path: &Path) -> Result<Self> {
        let root = guard::directory(path)?;
        let marker: Marker =
            serde_json::from_slice(&guard::small_file(&root.join(MARKER), 16 * 1024)?)?;
        ensure!(
            marker.schema_version == 1
                && marker.product == PRODUCT
                && marker.layout == Layout::default(),
            "unsupported disk manifest"
        );
        ensure!(
            marker.disk_id.starts_with("devdisk-")
                && (9..=100).contains(&marker.disk_id.len())
                && marker
                    .disk_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "invalid disk identity"
        );
        for dir in marker.role.roots() {
            guard::directory(&root.join(dir))?;
        }
        Ok(Self { root, marker })
    }

    pub fn discover(path: &Path) -> Result<Self> {
        for current in path.canonicalize()?.ancestors() {
            if current.join(MARKER).try_exists()? {
                return Self::open(current);
            }
        }
        bail!("no DevDisk found")
    }

    pub fn profile(&self, profile: &str) -> Result<PathBuf> {
        let relative = profile_path(Path::new(""), profile)?;
        ensure!(
            self.marker.role.supports(profile),
            "wrong platform or data-only volume"
        );
        let path = guard::checked(&self.root, &relative)
            .context("missing profile, use a freshly initialized directory")?;
        for child in ["Projects", "Apps", "SDK", "Cache", "Imports", "Templates"] {
            guard::directory(&path.join(child))?;
        }
        Ok(path)
    }

    pub fn lock(&self, exclusive: bool) -> Result<fs::File> {
        let f = fs::File::open(self.root.join(MARKER))?;
        if exclusive {
            fs2::FileExt::try_lock_exclusive(&f)
        } else {
            fs2::FileExt::try_lock_shared(&f)
        }
        .context("DevDisk is in use. Close active sessions and retry")?;
        // Windows byte-range locks deny other handles read access. Read the locked handle.
        use std::io::Read;
        let mut data = Vec::new();
        (&f).take(16385).read_to_end(&mut data)?;
        ensure!(
            serde_json::from_slice::<Marker>(&data)? == self.marker,
            "drive changed"
        );
        Ok(f)
    }
}
