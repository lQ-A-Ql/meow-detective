use super::*;
use domain::DataSourceKind;

#[test]
#[ignore = "requires FORENSICS_DERIVED_BOOT_E01 with the private Linux boot image"]
fn private_linux_parent_preserves_the_boot_chain_and_logical_root_files() {
    let path = std::env::var_os("FORENSICS_DERIVED_BOOT_E01")
        .map(std::path::PathBuf::from)
        .expect("set FORENSICS_DERIVED_BOOT_E01");
    let open = || {
        evidence_access::datasource_service::open_evidence_reader(&path, &DataSourceKind::E01)
            .map_err(MountServiceError::from)
    };
    let mut inventory = BootInventory::default();
    let firmware = inventory.inspect_disk(open).unwrap();
    let mut reader = open().unwrap();
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader).unwrap();
    let offsets = probe
        .candidates
        .iter()
        .filter(|candidate| {
            candidate.kind == evidence_access::datasource_service::ImageFilesystemKind::LvmPool
        })
        .map(|candidate| candidate.offset)
        .collect::<Vec<_>>();
    assert!(!offsets.is_empty());
    let readers = offsets.iter().map(|_| open().unwrap()).collect();
    let pool = std::sync::Arc::new(fs_lvm::LvmPool::discover(readers, offsets).unwrap());
    for (index, volume) in pool.list_direct_volumes() {
        if !volume.visible || !volume.directly_mappable {
            continue;
        }
        let result = inventory.inspect_filesystems(|| {
            pool.open_volume(index)
                .map(|reader| Box::new(reader) as Box<dyn EvidenceReader>)
                .map_err(|error| MountServiceError::Reader(error.to_string()))
        });
        if volume.name == "root" {
            result.unwrap();
        }
    }
    assert!(
        firmware.is_some(),
        "parent boot firmware must be established"
    );
    assert!(
        inventory.kernel_pair,
        "matching kernel/initramfs files must be readable"
    );
    assert!(
        inventory.boot_configuration,
        "GRUB or loader configuration must be readable"
    );
    eprintln!(
        "firmware={firmware:?}, kernel_pair={}, boot_configuration={}, efi_fallback={}",
        inventory.kernel_pair, inventory.boot_configuration, inventory.needs_efi_fallback
    );
}

#[test]
#[ignore = "requires FORENSICS_CASE_ROOT with a retained derived Linux source"]
fn retained_derived_source_preflight_requires_the_current_root_mount_and_complete_media() {
    let root = std::env::var_os("FORENSICS_CASE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("explicit case root");
    let case = domain::CaseId(std::env::var("FORENSICS_CASE_ID").expect("explicit case ID"));
    let source = domain::DataSourceId(
        std::env::var("FORENSICS_DATA_SOURCE_ID").expect("explicit source ID"),
    );
    let conn = persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
    let facts = crate::mount_service::emulation_preflight(&conn, &root, &case, &source).unwrap();
    let plan = facts.media_plan.unwrap();
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert!(!plan.media.is_empty());
    assert!(plan.boot_data_source_id.is_some());
    eprintln!(
        "retained source has {} media, firmware={}, no boot blockers",
        plan.media.len(),
        plan.firmware
    );
}
