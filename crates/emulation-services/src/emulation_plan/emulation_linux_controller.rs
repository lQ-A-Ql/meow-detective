use std::io::Read;

use evidence_core::FileSystemReader;
use evidence_emulation::VmdkAdapter;

use super::EmulationPlanError;

mod initramfs;
use initramfs::{inspect_initramfs_driver_names, is_kernel_module_entry};

const MAX_INITRAMFS_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LinuxControllerEvidence {
    ide: bool,
    lsi: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxControllerDecision {
    pub(crate) adapter: VmdkAdapter,
    pub(crate) reason: &'static str,
}

impl LinuxControllerEvidence {
    pub(crate) fn decision_for_media(
        self,
        count: usize,
    ) -> Result<LinuxControllerDecision, EmulationPlanError> {
        if count > 2 && self.lsi {
            Ok(LinuxControllerDecision {
                adapter: VmdkAdapter::LsiLogic,
                reason: "initramfs contains mptspi; selected SCSI for multiple media",
            })
        } else {
            self.decision()
        }
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.ide |= other.ide;
        self.lsi |= other.lsi;
    }

    pub(crate) fn decision(self) -> Result<LinuxControllerDecision, EmulationPlanError> {
        if self.ide {
            return Ok(LinuxControllerDecision {
                adapter: VmdkAdapter::Ide,
                reason: "initramfs contains ata_piix; selected IDE",
            });
        }
        if self.lsi {
            return Ok(LinuxControllerDecision {
                adapter: VmdkAdapter::LsiLogic,
                reason: "initramfs contains mptspi; selected LsiLogic",
            });
        }
        Err(EmulationPlanError::Unsupported(
            "no supported initramfs storage driver was found".into(),
        ))
    }
}

pub(crate) fn inspect_initramfs(
    fs: &dyn FileSystemReader,
    path: &str,
) -> Result<LinuxControllerEvidence, EmulationPlanError> {
    let mut evidence = inspect_builtin_modules(fs, path)?;
    let bytes = read_file_bounded(fs, path, MAX_INITRAMFS_BYTES)?
        .ok_or_else(|| EmulationPlanError::NotFound("initramfs".into()))?;
    let (ide, lsi) = inspect_initramfs_driver_names(&bytes)?;
    evidence.merge(LinuxControllerEvidence { ide, lsi });
    Ok(evidence)
}

fn inspect_builtin_modules(
    fs: &dyn FileSystemReader,
    initramfs: &str,
) -> Result<LinuxControllerEvidence, EmulationPlanError> {
    let name = initramfs.rsplit('/').next().unwrap_or(initramfs);
    let version = name.strip_prefix("initrd.img-").or_else(|| {
        name.strip_prefix("initramfs-")
            .map(|name| name.strip_suffix(".img").unwrap_or(name))
    });
    let Some(version) = version else {
        return Ok(LinuxControllerEvidence::default());
    };
    let mut evidence = LinuxControllerEvidence::default();
    for root in ["lib/modules", "usr/lib/modules"] {
        let path = format!("{root}/{version}/modules.builtin");
        let Some(bytes) = read_file_bounded(fs, &path, 1024 * 1024)? else {
            continue;
        };
        for line in bytes.split(|byte| *byte == b'\n') {
            evidence.ide |= is_kernel_module_entry(line, b"ata_piix.ko");
            evidence.lsi |= is_kernel_module_entry(line, b"mptspi.ko");
        }
    }
    Ok(evidence)
}

fn read_file_bounded(
    fs: &dyn FileSystemReader,
    path: &str,
    limit: usize,
) -> Result<Option<Vec<u8>>, EmulationPlanError> {
    let file = match fs.open_file(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(EmulationPlanError::SourceMetadata(error)),
    };
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(EmulationPlanError::Unsupported(
            "Linux boot metadata exceeds read budget".into(),
        ));
    }
    Ok(Some(bytes))
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation_linux_controller.rs"]
mod tests;
