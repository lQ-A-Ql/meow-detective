use domain::{CaseId, DataSourceId};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use std::{collections::BTreeSet, path::Path};
use transport::dto::{EmulationMediaDto, EmulationMediaPlanDto, EmulationPreflightDto};

use super::{emulation_media::EmulationMediaPlan, MountServiceError};

pub(super) fn inspect(
    conn: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    plan: &EmulationMediaPlan,
) -> Result<super::preflight_cache::Facts, MountServiceError> {
    let ready =
        source_kernel::source_db::open_ready_source_read_only_by_id(conn, root, case, source)
            .map_err(|error| MountServiceError::SourceNotReady(error.to_string()))?;
    let repo = persistence_source::repositories::file_repo::FileRepo::new(&ready.connection);
    let mut facts = super::emulation::linux_preflight(conn, case, &ready, &repo, source)?;
    let mut inventory = super::emulation_boot_inventory::BootInventory::default();
    let mut media = Vec::new();
    for (item, reference) in &plan.media {
        let firmware = inventory.inspect_disk(|| {
            super::emulation_media_reader::open(conn, root, case, item, reference)
        })?;
        let content = SourceRevisionRepo::new(conn)
            .find_revision(reference)?
            .ok_or_else(|| MountServiceError::SourceNotReady("media revision is missing".into()))?;
        media.push(EmulationMediaDto {
            data_source_id: item.id.0.clone(),
            name: item.name.clone(),
            kind: item.kind.to_string(),
            source_revision: reference.revision,
            logical_bytes: content.logical_size,
        });
        if let Some(firmware) = firmware {
            inventory
                .boot_candidates
                .push((item.id.0.clone(), firmware));
        }
    }
    // The selected LV may hold /boot inside its own filesystem.
    inventory.inspect_filesystems(|| {
        evidence_access::datasource_service::open_evidence_reader(
            &plan.selected.source_path,
            &plan.selected.kind,
        )
        .map_err(Into::into)
    })?;
    let mut blockers = BTreeSet::new();
    if !super::emulation_root_binding::matches(&plan.selected)? {
        blockers.insert("root-mount-mismatch".into());
    }
    let controllers = annotate_installs(
        &mut facts.preflight,
        &inventory,
        &mut blockers,
        &ready.connection,
        &plan.selected,
        &case.0,
    )?;
    let guest = media_guest_profile(
        &ready.connection,
        &case.0,
        &plan.selected,
        controllers,
        plan.media.len(),
    )?;
    if plan.media.len() > 2 && guest.disk_adapter == evidence_emulation::VmdkAdapter::Ide {
        blockers.insert("ide-media-limit".into());
    }
    facts.guest = Some(guest);
    let boot = inventory.boot_candidates.first();
    if boot.is_none() {
        blockers.insert("no-boot-media".into());
    }
    if !inventory.boot_configuration {
        blockers.insert("no-boot-configuration".into());
    }
    if inventory.needs_efi_fallback && boot.is_some_and(|(_, firmware)| firmware == "efi") {
        for install in &mut facts.preflight.installs {
            if !install
                .boot_risk_notes
                .iter()
                .any(|note| note == "no-efi-fallback")
            {
                install.boot_risk_notes.push("no-efi-fallback".into());
            }
        }
    }
    facts.preflight.media_plan = Some(EmulationMediaPlanDto {
        media,
        boot_data_source_id: boot.map(|(id, _)| id.clone()),
        firmware: boot
            .map_or("bios", |(_, firmware)| firmware.as_str())
            .into(),
        blockers: blockers.into_iter().collect(),
    });
    Ok(facts)
}

fn media_guest_profile(
    connection: &rusqlite::Connection,
    case_id: &str,
    source: &domain::DataSource,
    controllers: super::emulation_linux_controller::LinuxControllerEvidence,
    media_count: usize,
) -> Result<super::emulation_linux::LinuxGuestProfile, MountServiceError> {
    let partitions = evidence_access::partition_query_service::PartitionQueryRepo::new(connection)
        .find_by_data_source(&source.id.0)?;
    let context =
        super::emulation::EvidenceContext::new(case_id, &source.source_path, &source.kind);
    let mut guest =
        super::emulation_linux::inspect_guest_profile(&context, &partitions, controllers)?;
    let decision = controllers.decision_for_media(media_count)?;
    guest.disk_adapter = decision.adapter;
    guest.disk_adapter_reason = decision.reason.into();
    Ok(guest)
}

fn annotate_installs(
    preflight: &mut EmulationPreflightDto,
    inventory: &super::emulation_boot_inventory::BootInventory,
    blockers: &mut BTreeSet<String>,
    source_conn: &rusqlite::Connection,
    source: &domain::DataSource,
    case_id: &str,
) -> Result<super::emulation_linux_controller::LinuxControllerEvidence, MountServiceError> {
    if preflight.installs.is_empty() {
        blockers.insert("no-linux-install".into());
    }
    let partitions = evidence_access::partition_query_service::PartitionQueryRepo::new(source_conn);
    let context =
        super::emulation::EvidenceContext::new(case_id, &source.source_path, &source.kind);
    let mut controllers = super::emulation_linux_controller::LinuxControllerEvidence::default();
    for install in &mut preflight.installs {
        let record = partitions
            .find_by_data_source_and_index(&source.id.0, install.partition_index as usize)?
            .ok_or_else(|| MountServiceError::NotFound("Linux system partition".into()))?;
        let fs = super::emulation_linux::open_linux_fs(&context, &record)?;
        let assets = super::emulation_boot_binding::inspect_bound_boot(fs.as_ref(), |spec| {
            super::emulation_boot_binding::lookup_assets(&inventory.volumes, spec)
        })?;
        install.kernel_present = Some(assets.kernel);
        controllers.merge(assets.controllers);
        install.boot_risk_notes.retain(|note| note != "no-kernel");
        if !assets.kernel {
            install.boot_risk_notes.push("no-kernel".into());
        }
        for note in &install.boot_risk_notes {
            if matches!(note.as_str(), "no-init" | "no-fstab") {
                blockers.insert(note.clone());
            }
        }
        if !assets.pair {
            blockers.insert("no-kernel-initramfs-pair".into());
        }
    }
    Ok(controllers)
}
