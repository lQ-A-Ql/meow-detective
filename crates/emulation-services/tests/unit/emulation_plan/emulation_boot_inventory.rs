use super::*;
use domain::DataSourceKind;

#[test]
fn boot_inventory_opens_partitioned_media_once_and_requires_an_efi_loader() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("boot.raw");
    let mut bytes = vec![0; 256 * 1024];
    bytes[0] = 0xeb;
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    bytes[450] = 0x83;
    bytes[454..458].copy_from_slice(&128u32.to_le_bytes());
    bytes[458..462].copy_from_slice(&128u32.to_le_bytes());
    std::fs::write(&path, &bytes).unwrap();
    let mut opens = 0;
    let mut inventory = BootInventory::default();
    let firmware = inventory
        .inspect_disk(|| {
            opens += 1;
            Ok(Box::new(evidence_core::RawImageReader::open(&path)?))
        })
        .unwrap();
    assert_eq!(firmware.as_deref(), Some("bios"));
    assert_eq!(opens, 1);

    bytes[450] = 0xee;
    bytes[512..520].copy_from_slice(b"EFI PART");
    bytes[524..528].copy_from_slice(&92u32.to_le_bytes());
    bytes[584..592].copy_from_slice(&8u64.to_le_bytes());
    bytes[592..596].copy_from_slice(&1u32.to_le_bytes());
    bytes[596..600].copy_from_slice(&128u32.to_le_bytes());
    bytes[4096..4112].copy_from_slice(&[
        0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
    ]);
    bytes[4128..4136].copy_from_slice(&128u64.to_le_bytes());
    bytes[4136..4144].copy_from_slice(&255u64.to_le_bytes());
    std::fs::write(&path, &bytes).unwrap();
    assert!(inventory
        .inspect_disk(|| { Ok(Box::new(evidence_core::RawImageReader::open(&path)?)) })
        .unwrap()
        .is_none());
}

#[test]
#[ignore = "requires FORENSICS_DERIVED_BOOT_E01 with the private Linux boot image"]
fn private_linux_parent_preserves_the_boot_chain_and_logical_root_files() {
    let path = std::env::var_os("FORENSICS_DERIVED_BOOT_E01")
        .map(std::path::PathBuf::from)
        .expect("set FORENSICS_DERIVED_BOOT_E01");
    let open = || {
        evidence_access::datasource_service::open_evidence_reader(&path, &DataSourceKind::E01)
            .map_err(EmulationPlanError::from)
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
                .map_err(|error| EmulationPlanError::Reader(error.to_string()))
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
        inventory.volumes.iter().any(|volume| volume.assets.pair),
        "matching kernel/initramfs files must be readable"
    );
    assert!(
        inventory.boot_configuration,
        "GRUB or loader configuration must be readable"
    );
    eprintln!(
        "firmware={firmware:?}, boot_configuration={}, efi_fallback={}",
        inventory.boot_configuration, inventory.needs_efi_fallback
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
    let mut conn = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
    let facts = crate::emulation_plan::EmulationService::new(&mut conn, &root, &case)
        .preflight(&source)
        .unwrap()
        .preflight;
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
