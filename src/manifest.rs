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

const PROFILE_DIRS: [&str; 6] = ["Projects", "Apps", "SDK", "Cache", "Imports", "Templates"];
const PLACEHOLDERS: [&str; 9] = [
    "Apps", "SDK", "Projects", "Tools", "AI", "Config", "Cache", "Manifest", "Logs",
];

impl Role {
    fn directories(self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = self.roots().iter().map(PathBuf::from).collect();
        for (folder, profiles) in [
            ("DevMac", &["mac-arm64", "mac-x64"][..]),
            ("DevWin", &["windows-x64"][..]),
        ] {
            if self.roots().contains(&folder) {
                for profile in profiles {
                    let dir = Path::new(folder).join(profile);
                    paths.push(dir.clone());
                    paths.extend(PROFILE_DIRS.map(|name| dir.join(name)));
                }
            }
        }
        if self.roots().contains(&"Shared") {
            for name in ["Documents", "Models", "Transfers"] {
                paths.push(Path::new("Shared").join(name));
            }
        }
        paths
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitPlan {
    pub role: Role,
    pub existing_id: Option<String>,
    pub preserve: Vec<PathBuf>,
    pub create: Vec<PathBuf>,
}

// Only dedicated DevDisk roots may reuse empty folders from a manual setup
// or from an interruption before the final marker write. Never import a tree.
fn scaffold(root: &Path, role: Role, layout: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut preserve = Vec::new();
    for item in walkdir::WalkDir::new(root)
        .follow_root_links(false)
        .min_depth(1)
    {
        let entry = item?;
        let rel = entry.path().strip_prefix(root)?;
        let m = fs::symlink_metadata(entry.path())?;
        ensure!(!guard::linked(&m), "拒绝链接或重解析点 {rel:?}");
        ensure!(
            matches!(role, Role::Mac | Role::Windows | Role::Shared)
                && root.file_name().is_some_and(|s| s == "DevDisk"),
            "refusing to initialize a non-empty directory"
        );
        let finder = rel.file_name().is_some_and(|s| s == ".DS_Store") && m.is_file();
        let placeholder = role == Role::Mac && PLACEHOLDERS.iter().any(|p| rel == Path::new(p));
        ensure!(
            finder || (m.is_dir() && (placeholder || layout.iter().any(|p| p == rel))),
            "发现已有资料或未知目录 {rel:?}，已停止初始化。请保留并检查原目录"
        );
        preserve.push(rel.to_owned());
    }
    preserve.sort();
    Ok(preserve)
}

impl Disk {
    pub fn validate_layout(&self) -> Result<()> {
        for rel in self.marker.role.directories() {
            let path = guard::checked(&self.root, &rel)?;
            ensure!(path.is_dir(), "开发盘目录异常 {rel:?}");
        }
        Ok(())
    }

    pub fn plan_init(path: &Path, role: Role) -> Result<InitPlan> {
        let mut plan = InitPlan {
            role,
            existing_id: None,
            preserve: Vec::new(),
            create: role.directories(),
        };
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let parent = path.parent().context("missing parent directory")?;
                ensure!(
                    parent.as_os_str().is_empty() || parent.is_dir(),
                    "parent must already exist"
                );
                return Ok(plan);
            }
            Err(error) => return Err(error.into()),
            Ok(_) => (),
        }
        let root = guard::directory(path)?;
        if root.join(MARKER).try_exists()? {
            let found = Self::open(&root)?;
            ensure!(
                found.marker.role == role,
                "different role, existing layout was left intact"
            );
            found.validate_layout()?;
            plan.existing_id = Some(found.marker.disk_id);
            plan.create.clear();
        } else {
            plan.preserve = scaffold(&root, role, &plan.create)?;
            plan.create.retain(|p| !plan.preserve.contains(p));
        }
        Ok(plan)
    }

    pub fn init(path: &Path, role: Role) -> Result<Self> {
        let plan = Self::plan_init(path, role)?;
        if let Some(id) = plan.existing_id {
            let existing = Self::open(path)?;
            ensure!(
                existing.marker.disk_id == id && existing.marker.role == role,
                "drive changed"
            );
            return Ok(existing);
        }
        if !path.try_exists()? {
            fs::create_dir(path).context("parent must already exist")?;
        }
        let root = guard::directory(path)?;
        for rel in plan.create {
            let parent = guard::checked(&root, rel.parent().unwrap())?;
            fs::create_dir(parent.join(rel.file_name().unwrap()))?;
        }
        if matches!(role, Role::Mac | Role::Windows | Role::Shared)
            && root.file_name().is_some_and(|s| s == "DevDisk")
        {
            let ready = Self::plan_init(&root, role)?;
            ensure!(
                ready.existing_id.is_none() && ready.create.is_empty(),
                "目录已变化，已停止写入标记"
            );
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
        for child in PROFILE_DIRS {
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
