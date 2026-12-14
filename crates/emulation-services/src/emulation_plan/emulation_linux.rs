//! Linux installation probing for the emulation preflight.
//!
//! Detection runs against the import-built file catalog first
//! (`/etc/os-release`), then each found install is enriched from the
//! filesystem itself: distro identity, bootable kernel, fstab and init.
//! LVM logical volumes are read through `fs-lvm`'s `LvReader`. The probe
//! feeds the VMware guestOS mapping and the boot-risk annotations shown in
//! the UI. Filesystem read failures propagate to the caller.

use domain::emulation::{
    EmulationInstall as EmulationInstallDto,
    EmulationInstallPlatform as EmulationInstallPlatformDto,
};
use domain::DataSourceId;
use evidence_access::partition_query_service::PartitionQueryRepo as PartitionRepo;
use evidence_core::{EvidenceReader, FileSystemReader};
use persistence_source::repositories::file_repo::FileRepo;

use super::emulation::EvidenceContext;
use super::emulation_linux_controller::LinuxControllerEvidence;
use super::emulation_linux_network::linux_network_pci_slot;
use super::EmulationPlanError;

/// Catalog-only detection: a partition holding `/etc/os-release` (or the
/// `/usr/lib/os-release` fallback location) is a Linux system root
/// candidate. Fields that need file contents stay empty here and are filled
/// by the filesystem enrichment.
pub(crate) fn linux_installs_from_catalog(
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
    partitions: &[evidence_access::partition_query_service::PartitionRecord],
) -> Result<Vec<EmulationInstallDto>, EmulationPlanError> {
    let mut installs = Vec::new();
    for partition in partitions {
        let partition_index = partition.partition_index as usize;
        let has_os_release = path_present(repo, data_source_id, partition_index, "etc/os-release")?
            || path_present(repo, data_source_id, partition_index, "usr/lib/os-release")?;
        if !has_os_release {
            continue;
        }
        installs.push(linux_install_skeleton(partition_index as u32));
    }
    Ok(installs)
}

pub(crate) fn linux_install_skeleton(partition_index: u32) -> EmulationInstallDto {
    EmulationInstallDto {
        partition_index,
        platform: EmulationInstallPlatformDto::Linux,
        osdata_present: false,
        sam_present: false,
        utilman_bypass_available: false,
        osdata_empty: None,
        os_release_pretty_name: None,
        kernel_present: None,
        fstab_present: None,
        boot_risk_notes: Vec::new(),
    }
}

fn path_present(
    repo: &FileRepo<'_>,
    data_source_id: &DataSourceId,
    partition_index: usize,
    path: &str,
) -> Result<bool, EmulationPlanError> {
    Ok(repo
        .find_by_partition_and_path(data_source_id, partition_index, path)?
        .is_some())
}

/// Enrich the installation metadata from its filesystem and the disk's Linux
/// boot partitions.
pub(crate) fn enrich_linux_installs_from_fs(
    context: &EvidenceContext,
    partitions: &PartitionRepo<'_>,
    data_source_id: &DataSourceId,
    installs: &mut [EmulationInstallDto],
) -> Result<LinuxControllerEvidence, EmulationPlanError> {
    let all_partitions = partitions.find_by_data_source(&data_source_id.0)?;
    let mut controllers = LinuxControllerEvidence::default();
    for install in installs.iter_mut() {
        let Some(probe) =
            probe_linux_install(context, partitions, data_source_id, install.partition_index)?
        else {
            return Err(EmulationPlanError::NotFound(
                "Linux system partition".to_string(),
            ));
        };
        install.os_release_pretty_name = probe.pretty_name;
        install.kernel_present = Some(probe.kernel_present);
        install.fstab_present = Some(probe.fstab_present);
        install.boot_risk_notes = probe.risk_notes;
        let record = all_partitions
            .iter()
            .find(|record| record.partition_index == install.partition_index)
            .ok_or_else(|| EmulationPlanError::NotFound("Linux system partition".into()))?;
        let root = open_linux_fs(context, record)?;
        let assets = super::emulation_boot_binding::inspect_bound_boot(root.as_ref(), |spec| {
            let mut matches = all_partitions.iter().filter(|record| {
                evidence_access::file_service::matches_linux_root_spec(
                    spec,
                    record.filesystem_uuid.as_deref(),
                    record.gpt_partition_uuid.as_deref(),
                    record
                        .lvm_vg_name
                        .as_deref()
                        .zip(record.lvm_lv_name.as_deref()),
                )
            });
            let Some(record) = matches.next() else {
                return Ok(None);
            };
            if matches.next().is_some() {
                return Err(EmulationPlanError::Unsupported(
                    "ambiguous /boot volume".into(),
                ));
            }
            let fs = open_linux_fs(context, record)?;
            super::emulation_boot_binding::inspect_assets(fs.as_ref(), "").map(Some)
        })?;
        install.kernel_present = Some(assets.kernel);
        controllers.merge(assets.controllers);
        install.boot_risk_notes.retain(|note| note != "no-kernel");
        if !assets.kernel {
            install.boot_risk_notes.push("no-kernel".into());
        }
    }
    Ok(controllers)
}

pub(crate) struct LinuxFsProbe {
    pretty_name: Option<String>,
    kernel_present: bool,
    fstab_present: bool,
    risk_notes: Vec<String>,
}
fn probe_linux_install(
    context: &EvidenceContext,
    partitions: &PartitionRepo<'_>,
    data_source_id: &DataSourceId,
    partition_index: u32,
) -> Result<Option<LinuxFsProbe>, EmulationPlanError> {
    let Some(record) =
        partitions.find_by_data_source_and_index(&data_source_id.0, partition_index as usize)?
    else {
        return Ok(None);
    };
    let fs = open_linux_fs(context, &record)?;
    probe_linux_fs_root(fs.as_ref(), record.filesystem.as_deref().unwrap_or(""))
}

/// Probe an opened Linux root filesystem: distro identity, bootable kernel,
/// fstab and init presence, plus structured boot-risk annotations.
pub(crate) fn probe_linux_fs_root(
    fs: &dyn FileSystemReader,
    fs_label: &str,
) -> Result<Option<LinuxFsProbe>, EmulationPlanError> {
    let etc = match fs.list_children("etc") {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(EmulationPlanError::SourceMetadata(error)),
    };
    // /sbin/init is a symlink chain on usrmerge/systemd layouts; check the
    // physical target too in case the reader does not follow symlinks.
    let has_init = has_file(fs, "sbin/init")
        || has_file(fs, "lib/systemd/systemd")
        || has_file(fs, "usr/lib/systemd/systemd")
        || has_file(fs, "bin/init");
    let pretty_name = os_release_from_filesystem(fs)?.and_then(|info| info.pretty_name);
    let kernel_present = match fs.list_children("boot") {
        Ok(children) => children.iter().any(|node| {
            !node.is_dir && (node.name.starts_with("vmlinuz") || node.name.starts_with("bzImage"))
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(EmulationPlanError::SourceMetadata(error)),
    };
    let fstab_present = etc.iter().any(|node| !node.is_dir && node.name == "fstab");
    let mut risk_notes = Vec::new();
    if !kernel_present {
        risk_notes.push("no-kernel".to_string());
    }
    if !fstab_present {
        risk_notes.push("no-fstab".to_string());
    }
    if !has_init {
        risk_notes.push("no-init".to_string());
    }
    if fs_label == "Btrfs" {
        risk_notes.push("btrfs-root".to_string());
    }
    super::emulation_linux_services::annotate_service_risks(fs, &mut risk_notes);
    Ok(Some(LinuxFsProbe {
        pretty_name,
        kernel_present,
        fstab_present,
        risk_notes,
    }))
}

fn has_file(fs: &dyn FileSystemReader, path: &str) -> bool {
    fs.open_file(path).is_ok()
}

/// Map an os-release `ID` to the VMware guestid. Unknown or missing distros
/// fall back to the generic 64-bit Linux 5.x profile.
pub fn linux_guest_os_id(distro_id: Option<&str>) -> &'static str {
    match distro_id.unwrap_or("") {
        "ubuntu" => "ubuntu-64",
        "debian" => "debian12-64",
        "rhel" => "rhel8-64",
        "centos" => "centos-64",
        "ol" | "oraclelinux" => "oraclelinux-64",
        _ => "other5xlinux-64",
    }
}

pub(super) fn open_linux_fs(
    context: &EvidenceContext,
    record: &evidence_access::partition_query_service::PartitionRecord,
) -> Result<std::rc::Rc<dyn FileSystemReader>, EmulationPlanError> {
    if let Some(fs) = context
        .filesystems
        .borrow_mut()
        .get(&record.partition_index)
    {
        return Ok(fs.clone());
    }
    let fs_label = record
        .filesystem
        .as_deref()
        .ok_or_else(|| EmulationPlanError::Reader("Linux filesystem type is missing".into()))?;
    let reader = open_linux_volume_reader(context, record)?;
    let fs: std::rc::Rc<dyn FileSystemReader> = open_fs_by_label(reader, fs_label)?.into();
    context
        .filesystems
        .borrow_mut()
        .put(record.partition_index, fs.clone());
    Ok(fs)
}

/// The volume-level reader beneath the filesystem: a partition window for
/// direct partitions, the LV reader for LVM logical volumes.
pub(super) fn open_linux_volume_reader(
    context: &EvidenceContext,
    record: &evidence_access::partition_query_service::PartitionRecord,
) -> Result<Box<dyn EvidenceReader>, EmulationPlanError> {
    if record.lvm_lv_name.is_some() {
        return open_lvm_lv_reader(context, record);
    }
    let reader = context.reader()?;
    let length = (record.length > 0).then_some(record.length);
    let window = evidence_core::PartitionWindowReader::new(reader, record.offset, length)?;
    Ok(Box::new(window))
}

fn open_lvm_lv_reader(
    context: &EvidenceContext,
    record: &evidence_access::partition_query_service::PartitionRecord,
) -> Result<Box<dyn EvidenceReader>, EmulationPlanError> {
    let candidate = evidence_access::file_service::preview_partition_candidate_from_record(record)
        .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    let identity = candidate
        .lvm_identity
        .as_ref()
        .ok_or_else(|| EmulationPlanError::Reader("LVM identity is missing".into()))?;
    let reader = context
        .lvm
        .borrow_mut()
        .open_volume_with_source_reader(&context.source_path, identity, &mut |path, source| {
            let kind = match source {
                Some(source) => source.source_kind.as_ref().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "LVM member source kind is missing",
                    )
                })?,
                None => &context.kind,
            };
            evidence_access::file_service::open_host_evidence_reader(
                &kind.to_string(),
                path,
                &context.case_id,
            )
            .map_err(std::io::Error::other)
            .and_then(|reader| context.scope.wrap(reader))
        })
        .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    Ok(context.scope.wrap(reader)?)
}

fn open_fs_by_label(
    reader: Box<dyn EvidenceReader>,
    fs_label: &str,
) -> Result<Box<dyn FileSystemReader>, EmulationPlanError> {
    let kind = fs_label.parse().map_err(
        |error: evidence_access::datasource_service::DataSourceError| {
            EmulationPlanError::Unsupported(error.to_string())
        },
    )?;
    let filesystem: Box<dyn FileSystemReader> =
        evidence_access::file_service::open_block_filesystem(kind, reader, 0, None)
            .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
    Ok(filesystem)
}

pub(super) fn inspect_guest_profile(
    context: &EvidenceContext,
    all_partitions: &[evidence_access::partition_query_service::PartitionRecord],
    controller_evidence: LinuxControllerEvidence,
) -> Result<LinuxGuestProfile, EmulationPlanError> {
    let mut distro_id = None;
    let mut network_pci_slot = None;
    for record in all_partitions {
        let Some(fs_label) = record.filesystem.as_deref() else {
            continue;
        };
        if !matches!(fs_label, "Ext4" | "XFS" | "Btrfs") {
            continue;
        }
        let fs = open_linux_fs(context, record)?;
        if distro_id.is_none() {
            distro_id = os_release_from_filesystem(fs.as_ref())?.and_then(|info| info.id);
        }
        if network_pci_slot.is_none() {
            network_pci_slot = linux_network_pci_slot(fs.as_ref());
        }
        if distro_id.is_some() && network_pci_slot.is_some() {
            break;
        }
    }
    let controller = controller_evidence.decision()?;
    Ok(LinuxGuestProfile {
        guest_os: linux_guest_os_id(distro_id.as_deref()).to_string(),
        disk_adapter: controller.adapter,
        disk_adapter_reason: controller.reason.to_string(),
        network_pci_slot: network_pci_slot.unwrap_or(33),
    })
}

pub(super) fn os_release_from_filesystem(
    fs: &dyn FileSystemReader,
) -> Result<Option<artifacts_linux::OsReleaseInfo>, artifacts_linux::LinuxArtifactError> {
    artifacts_linux::resolve_os_release(|path| {
        let (parent, name) = path.rsplit_once('/').ok_or_else(|| {
            artifacts_linux::LinuxArtifactError::ParseError {
                parser: "os-release",
                message: "invalid source path".into(),
            }
        })?;
        let children = match fs.list_children(parent) {
            Ok(children) => children,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let Some(node) = children
            .into_iter()
            .find(|node| node.name == name && !node.is_dir)
        else {
            return Ok(None);
        };
        if node.size > artifacts_linux::MAX_OS_RELEASE_BYTES as u64 {
            return Err(artifacts_linux::LinuxArtifactError::ParseError {
                parser: "os-release",
                message: "input exceeds byte limit".into(),
            });
        }
        let bytes = fs.read_file_range(path, 0, artifacts_linux::MAX_OS_RELEASE_BYTES + 1)?;
        if bytes.len() as u64 != node.size {
            return Err(artifacts_linux::LinuxArtifactError::ParseError {
                parser: "os-release",
                message: "input was truncated".into(),
            });
        }
        Ok(Some(artifacts_linux::OsReleaseFileInput {
            unix_mode: node.unix_mode,
            bytes,
        }))
    })
}

#[derive(Clone)]
pub struct LinuxGuestProfile {
    pub guest_os: String,
    pub disk_adapter: evidence_emulation::VmdkAdapter,
    pub disk_adapter_reason: String,
    /// PCI slot used to preserve the guest's configured predictable NIC name.
    pub network_pci_slot: u16,
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation_linux.rs"]
mod tests;
