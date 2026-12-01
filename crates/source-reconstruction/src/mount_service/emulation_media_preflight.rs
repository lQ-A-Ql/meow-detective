use domain::{CaseId, DataSourceId};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use std::{collections::BTreeSet, path::Path};
use transport::dto::{EmulationMediaDto, EmulationMediaPlanDto, EmulationPreflightDto};

use super::{emulation_media::plan_emulation_media, MountServiceError};

pub(super) fn inspect(
    conn: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
) -> Result<super::preflight_cache::Facts, MountServiceError> {
    let plan = plan_emulation_media(conn, case, source)?;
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
            .current(&case.0, &item.id.0)?
            .1;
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
    annotate_installs(&mut facts.preflight, &inventory, &mut blockers);
    let boot = inventory.boot_candidates.first();
    if boot.is_none() {
        blockers.insert("no-boot-media".into());
    }
    if !inventory.boot_configuration {
        blockers.insert("no-boot-configuration".into());
    }
    if let Some(guest) = facts.guest.as_mut() {
        let decision = inventory.controllers.decision_for_media(plan.media.len());
        guest.disk_adapter = decision.adapter;
        guest.disk_adapter_reason = decision.reason.into();
        if !inventory.controllers.has_supported_driver() {
            blockers.insert("no-early-storage-driver".into());
        }
        if plan.media.len() > 2 && guest.disk_adapter == evidence_emulation::VmdkAdapter::Ide {
            blockers.insert("ide-media-limit".into());
        }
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

fn annotate_installs(
    preflight: &mut EmulationPreflightDto,
    inventory: &super::emulation_boot_inventory::BootInventory,
    blockers: &mut BTreeSet<String>,
) {
    if preflight.installs.is_empty() {
        blockers.insert("no-linux-install".into());
    }
    for install in &mut preflight.installs {
        if inventory.kernel_pair {
            install.kernel_present = Some(true);
            install.boot_risk_notes.retain(|note| note != "no-kernel");
        }
        for note in &install.boot_risk_notes {
            if matches!(note.as_str(), "no-init" | "no-fstab") {
                blockers.insert(note.clone());
            }
        }
        if !inventory.kernel_pair {
            blockers.insert("no-kernel-initramfs-pair".into());
        }
    }
}
