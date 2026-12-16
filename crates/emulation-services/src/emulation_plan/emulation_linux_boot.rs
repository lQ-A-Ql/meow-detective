//! Boot-path risk annotations for Linux emulation preflight: the GPT/ESP
//! fallback analysis and the XFS dirty-log detection. Both annotate the
//! preflight install list with `boot_risk_notes` consumed by the UI.

use domain::emulation::EmulationInstall as EmulationInstallDto;
use domain::DataSourceId;
use evidence_core::FileSystemReader;

use super::emulation::EvidenceContext;
use super::emulation_linux::open_linux_volume_reader;
use evidence_access::datasource_service::PartitionQueryRepo as PartitionRepo;

/// XFS log annotation for the boot path: a volume captured with pending
/// log transactions blocks the RHEL/CentOS GRUB builds before the kernel is
/// even reached. Every install on the disk is annotated when ANY XFS volume
/// is dirty — the separate-/boot layout makes a non-root XFS volume just as
/// boot-critical. Reads stay bounded by the snapshot limit.
pub(crate) fn annotate_xfs_log_risk(
    context: &EvidenceContext,
    partitions: &PartitionRepo<'_>,
    data_source_id: &DataSourceId,
    installs: &mut [EmulationInstallDto],
) -> Result<(), super::EmulationPlanError> {
    use fs_xfs::log::{assess_log_state, XfsLogState, XFS_LOG_MAX_SNAPSHOT_BYTES};

    if installs.is_empty() {
        return Ok(());
    }
    let records = partitions.find_by_data_source(&data_source_id.0)?;
    let mut assessments = Vec::new();
    for record in records
        .iter()
        .filter(|record| record.filesystem.as_deref() == Some("XFS"))
    {
        let reader = open_linux_volume_reader(context, record)?;
        let xfs = fs_xfs::XfsReader::open(reader, 0)?;
        let snapshot = xfs
            .read_internal_log_snapshot(XFS_LOG_MAX_SNAPSHOT_BYTES)
            .map_err(|error| super::EmulationPlanError::Reader(error.to_string()))?;
        let assessment = match assess_log_state(&snapshot) {
            XfsLogState::Clean => XfsLogAssessment::Clean,
            XfsLogState::Dirty => XfsLogAssessment::Dirty,
        };
        assessments.push(assessment);
    }
    annotate_xfs_assessments(installs, &assessments);
    Ok(())
}

/// Ext4 journal annotation for the boot path.  A dirty jbd2 journal is not a
/// generic warning: the guest will replay it during mount and can overwrite
/// a host-side password bypass.  The bypass service checkpoints it in the COW
/// before editing `/etc/shadow`; preflight surfaces the state so that the
/// investigator can see why that preparation is required.
pub(crate) fn annotate_ext4_journal_risk(
    context: &EvidenceContext,
    partitions: &PartitionRepo<'_>,
    data_source_id: &DataSourceId,
    installs: &mut [EmulationInstallDto],
) -> Result<(), super::EmulationPlanError> {
    if installs.is_empty() {
        return Ok(());
    }
    let records = partitions.find_by_data_source(&data_source_id.0)?;
    let mut assessments = Vec::new();
    for record in records
        .iter()
        .filter(|record| record.filesystem.as_deref() == Some("Ext4"))
    {
        let reader = open_linux_volume_reader(context, record)?;
        let fs = fs_ext4::Ext4Reader::open(reader, 0)?;
        match fs.journal_replay_required() {
            Ok(true) => assessments.push(Ext4JournalAssessment::Dirty),
            Ok(false) => assessments.push(Ext4JournalAssessment::Clean),
            Err(error) => {
                return Err(super::EmulationPlanError::Reader(error.to_string()));
            }
        }
    }
    annotate_ext4_assessments(installs, &assessments);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ext4JournalAssessment {
    Clean,
    Dirty,
}

fn annotate_ext4_assessments(
    installs: &mut [EmulationInstallDto],
    assessments: &[Ext4JournalAssessment],
) {
    if assessments.contains(&Ext4JournalAssessment::Dirty) {
        add_boot_risk(installs, "ext4-journal-dirty");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XfsLogAssessment {
    Clean,
    Dirty,
}

fn annotate_xfs_assessments(
    installs: &mut [EmulationInstallDto],
    assessments: &[XfsLogAssessment],
) {
    if assessments.contains(&XfsLogAssessment::Dirty) {
        add_boot_risk(installs, "xfs-log-dirty");
    }
}

pub(super) fn add_boot_risk(installs: &mut [EmulationInstallDto], risk: &str) {
    for install in installs.iter_mut() {
        add_install_risk(install, risk);
    }
}

pub(super) fn add_install_risk(install: &mut EmulationInstallDto, risk: &str) {
    if !install.boot_risk_notes.iter().any(|note| note == risk) {
        install.boot_risk_notes.push(risk.to_string());
    }
}

/// Disk-level boot-path annotation for GPT images. A fresh VM has an empty
/// NVRAM, so a GPT disk can only boot through GRUB's BIOS boot partition or
/// the ESP fallback loader `\EFI\BOOT\BOOTX64.EFI`; when neither exists the
/// firmware drops into its boot manager, which the `no-efi-fallback` note
/// surfaces to the investigator (the session-level EFI fallback installation
/// remediates it). Filesystem read failures propagate to the caller.
pub(crate) fn annotate_boot_path_risk(
    context: &EvidenceContext,
    installs: &mut [EmulationInstallDto],
) -> Result<(), super::EmulationPlanError> {
    if installs.is_empty() {
        return Ok(());
    }
    if let Some(assessment) = assess_gpt_disk_boot_path(context)? {
        annotate_boot_path_assessment(installs, assessment);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BootPathAssessment {
    /// A BIOS boot partition or the ESP fallback loader exists.
    BootPathPresent,
    /// Neither a BIOS boot partition nor an ESP fallback loader exists.
    NoEfiFallback,
}

fn annotate_boot_path_assessment(
    installs: &mut [EmulationInstallDto],
    assessment: BootPathAssessment,
) {
    match assessment {
        BootPathAssessment::NoEfiFallback => add_boot_risk(installs, "no-efi-fallback"),
        BootPathAssessment::BootPathPresent => {}
    }
}

/// Returns `None` for disks without a GPT table.
fn assess_gpt_disk_boot_path(
    context: &EvidenceContext,
) -> Result<Option<BootPathAssessment>, super::EmulationPlanError> {
    use evidence_core::volume::classify_partition_type;
    use evidence_core::volume::read_gpt_partitions;
    use evidence_core::volume::GptPartitionType;
    use evidence_core::volume::BIOS_BOOT_PARTITION_GUID;
    let mut reader = context.reader()?;
    let length = reader.info().size;
    let Some(partitions) = read_gpt_partitions(reader.as_mut(), length)? else {
        return Ok(None);
    };
    if partitions
        .iter()
        .any(|partition| partition.type_guid == BIOS_BOOT_PARTITION_GUID)
    {
        return Ok(Some(BootPathAssessment::BootPathPresent));
    }
    let esp = partitions.iter().find(|partition| {
        classify_partition_type(&partition.type_guid) == GptPartitionType::EfiSystem
    });
    let Some(esp) = esp else {
        return Ok(Some(BootPathAssessment::NoEfiFallback));
    };
    Ok(Some(if esp_fallback_loader_present(reader, esp)? {
        BootPathAssessment::BootPathPresent
    } else {
        BootPathAssessment::NoEfiFallback
    }))
}

fn esp_fallback_loader_present(
    reader: Box<dyn evidence_core::EvidenceReader>,
    esp: &evidence_core::volume::GptPartition,
) -> Result<bool, super::EmulationPlanError> {
    let invalid_partition =
        || super::EmulationPlanError::Reader("invalid ESP partition range".into());
    let esp_offset = esp
        .start_lba
        .checked_mul(512)
        .ok_or_else(invalid_partition)?;
    let esp_length = esp
        .end_lba
        .checked_sub(esp.start_lba)
        .and_then(|length| length.checked_add(1))
        .and_then(|length| length.checked_mul(512))
        .ok_or_else(invalid_partition)?;
    let window = evidence_core::PartitionWindowReader::new(reader, esp_offset, Some(esp_length))?;
    let fs = fs_fat::FatReader::open(Box::new(window), 0)?;
    match fs.open_file("EFI/BOOT/BOOTX64.EFI") {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation_linux_boot.rs"]
mod tests;
