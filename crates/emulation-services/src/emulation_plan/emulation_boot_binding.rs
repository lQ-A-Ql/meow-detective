use evidence_core::FileSystemReader;
use std::io::Read;

use super::EmulationPlanError;

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct BootAssets {
    pub kernel: bool,
    pub pair: bool,
    pub controllers: super::emulation_linux_controller::LinuxControllerEvidence,
}

#[derive(Default)]
pub(super) struct BootVolume {
    pub filesystem_uuid: Option<String>,
    pub partition_uuid: Option<String>,
    pub lvm: Option<(String, String)>,
    pub assets: BootAssets,
}

impl BootVolume {
    pub fn matches(&self, spec: &str) -> bool {
        evidence_access::file_service::matches_linux_root_spec(
            spec,
            self.filesystem_uuid.as_deref(),
            self.partition_uuid.as_deref(),
            self.lvm.as_ref().map(|(vg, lv)| (vg.as_str(), lv.as_str())),
        )
    }
}

pub(super) fn inspect_bound_boot(
    root: &dyn FileSystemReader,
    lookup: impl FnOnce(&str) -> Result<Option<BootAssets>, EmulationPlanError>,
) -> Result<BootAssets, EmulationPlanError> {
    let file = match root.open_file("etc/fstab") {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return inspect_assets(root, "boot");
        }
        Err(error) => return Err(EmulationPlanError::SourceMetadata(error)),
    };
    let mut bytes = Vec::new();
    file.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err(EmulationPlanError::Unsupported(
            "fstab exceeds 64 KiB".into(),
        ));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    let table = mount_fstab::Fstab::parse_str(text)
        .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    let mut mounts = table
        .entries
        .iter()
        .filter(|entry| entry.file.as_path() == std::path::Path::new("/boot"));
    let Some(boot) = mounts.next() else {
        return inspect_assets(root, "boot");
    };
    if mounts.next().is_some() {
        return Err(EmulationPlanError::Unsupported(
            "multiple /boot mounts".into(),
        ));
    }
    Ok(lookup(&boot.spec.to_string())?.unwrap_or_default())
}

pub(super) fn inspect_assets(
    fs: &dyn FileSystemReader,
    directory: &str,
) -> Result<BootAssets, EmulationPlanError> {
    let children = match fs.list_children(directory) {
        Ok(children) => children,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BootAssets::default())
        }
        Err(error) => return Err(EmulationPlanError::SourceMetadata(error)),
    };
    let mut assets = BootAssets::default();
    for kernel in children.iter().filter(|node| {
        !node.is_dir
            && node.size > 0
            && (node.name.starts_with("vmlinuz") || node.name.starts_with("bzImage"))
    }) {
        assets.kernel = true;
        if let Some((_, version)) = kernel.name.split_once('-') {
            for initramfs in children.iter().filter(|node| {
                !node.is_dir
                    && node.size > 0
                    && (node.name == format!("initrd.img-{version}")
                        || node.name == format!("initramfs-{version}.img"))
            }) {
                assets.pair = true;
                let path = if directory.is_empty() {
                    initramfs.name.clone()
                } else {
                    format!("{directory}/{}", initramfs.name)
                };
                assets
                    .controllers
                    .merge(super::emulation_linux_controller::inspect_initramfs(
                        fs, &path,
                    )?);
            }
        }
    }
    Ok(assets)
}

pub(super) fn lookup_assets(
    volumes: &[BootVolume],
    spec: &str,
) -> Result<Option<BootAssets>, EmulationPlanError> {
    let mut matches = volumes.iter().filter(|volume| volume.matches(spec));
    let first = matches.next();
    if matches.next().is_some() {
        return Err(EmulationPlanError::Unsupported(
            "ambiguous /boot volume".into(),
        ));
    }
    Ok(first.map(|volume| volume.assets))
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation_boot_binding.rs"]
mod tests;
