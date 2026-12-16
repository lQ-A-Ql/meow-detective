use domain::emulation::{
    EmulationMedia as EmulationMediaDto, EmulationMediaPlan as EmulationMediaPlanDto,
    EmulationPreflight as EmulationPreflightDto,
};
use domain::{CaseId, DataSourceId};
use source_kernel::source_runtime::binding_for_scope;
use source_kernel::source_runtime::SourceReadScope;
use std::{collections::BTreeSet, path::Path};

use super::{emulation_media::EmulationMediaPlan, EmulationPlanError};

struct InspectedMedia {
    media: Vec<EmulationMediaDto>,
    bindings: Vec<(domain::structure::SourceBinding, u64)>,
}

pub(super) fn inspect(
    conn: &impl persistence_sqlite::CaseReadAccess,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    plan: &EmulationMediaPlan,
    scope: &SourceReadScope,
) -> Result<super::preflight_cache::Facts, EmulationPlanError> {
    let ready =
        source_kernel::source_db::open_ready_source_read_only_by_id(conn, root, case, source)
            .map_err(|error| EmulationPlanError::SourceNotReady(error.to_string()))?;
    let repo = persistence_source::repositories::FileRepo::new(&ready.connection);
    let context = super::emulation::EvidenceContext::new(
        &case.0,
        &plan.selected.source_path,
        &plan.selected.kind,
        scope.clone(),
    );
    let mut facts = super::emulation::linux_preflight(&context, &ready, &repo, source)?;
    let mut inventory = super::emulation_boot_inventory::BootInventory::default();
    let InspectedMedia {
        mut media,
        bindings,
    } = inspect_media(conn, root, case, plan, &mut inventory)?;
    facts.media = bindings;
    // The selected LV may hold /boot inside its own filesystem.
    inventory.inspect_filesystems(|| {
        super::emulation_media_reader::open_for_scope(conn, root, case, &plan.selected, scope)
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
        &context,
    )?;
    let guest = media_guest_profile(
        &ready.connection,
        &context,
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
    let boot_id = boot.map(|(id, _)| id.as_str());
    media.sort_by_key(|item| {
        (
            Some(item.data_source_id.as_str()) != boot_id,
            item.data_source_id.clone(),
        )
    });
    facts.media.sort_by_key(|(binding, _)| {
        let source = &binding.capture().source.source_id;
        (Some(source.as_str()) != boot_id, source.clone())
    });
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

fn inspect_media(
    conn: &impl persistence_sqlite::CaseReadAccess,
    root: &Path,
    case: &CaseId,
    plan: &EmulationMediaPlan,
    inventory: &mut super::emulation_boot_inventory::BootInventory,
) -> Result<InspectedMedia, EmulationPlanError> {
    let mut media = Vec::with_capacity(plan.media.len());
    let mut bindings = Vec::with_capacity(plan.media.len());
    for medium in &plan.media {
        let item = &medium.source;
        let mut logical_bytes = None;
        let firmware = inventory.inspect_disk(|| {
            let reader = super::emulation_media_reader::open_for_scope(
                conn,
                root,
                case,
                item,
                &medium.scope,
            )?;
            logical_bytes = Some(reader.info().size);
            Ok(reader)
        })?;
        let logical_bytes = logical_bytes.expect("disk inspection opens the selected medium");
        bindings.push((binding_for_scope(&medium.scope), logical_bytes));
        media.push(EmulationMediaDto {
            data_source_id: item.id.0.clone(),
            name: item.name.clone(),
            kind: item.kind.to_string(),
            source_revision: medium.scope.source().revision,
            logical_bytes,
        });
        if let Some(firmware) = firmware {
            inventory
                .boot_candidates
                .push((item.id.0.clone(), firmware));
        }
    }
    Ok(InspectedMedia { media, bindings })
}

fn media_guest_profile(
    connection: &impl persistence_source::SourceReadAccess,
    context: &super::emulation::EvidenceContext,
    source: &domain::DataSource,
    controllers: super::emulation_linux_controller::LinuxControllerEvidence,
    media_count: usize,
) -> Result<super::emulation_linux::LinuxGuestProfile, EmulationPlanError> {
    let partitions = evidence_access::partition_query_service::PartitionQueryRepo::new(connection)
        .find_by_data_source(&source.id.0)?;
    let mut guest =
        super::emulation_linux::inspect_guest_profile(context, &partitions, controllers)?;
    let decision = controllers.decision_for_media(media_count)?;
    guest.disk_adapter = decision.adapter;
    guest.disk_adapter_reason = decision.reason.into();
    Ok(guest)
}

fn annotate_installs(
    preflight: &mut EmulationPreflightDto,
    inventory: &super::emulation_boot_inventory::BootInventory,
    blockers: &mut BTreeSet<String>,
    source_conn: &impl persistence_source::SourceReadAccess,
    source: &domain::DataSource,
    context: &super::emulation::EvidenceContext,
) -> Result<super::emulation_linux_controller::LinuxControllerEvidence, EmulationPlanError> {
    if preflight.installs.is_empty() {
        blockers.insert("no-linux-install".into());
    }
    let partitions = evidence_access::partition_query_service::PartitionQueryRepo::new(source_conn);
    let mut controllers = super::emulation_linux_controller::LinuxControllerEvidence::default();
    for install in &mut preflight.installs {
        let record = partitions
            .find_by_data_source_and_index(&source.id.0, install.partition_index as usize)?
            .ok_or_else(|| EmulationPlanError::NotFound("Linux system partition".into()))?;
        let fs = super::emulation_linux::open_linux_fs(context, &record)?;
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
