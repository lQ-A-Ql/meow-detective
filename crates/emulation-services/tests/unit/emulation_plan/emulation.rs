use domain::error::ServiceErrorCategory;
use evidence_emulation::{CowDisk, CowDiskConfig};

use crate::emulation_plan::{EmulationPlanError, EmulationService};
use crate::tests::{concurrent_revision, registered_case::RegisteredCase};

#[test]
fn prepared_emulation_retains_capture_and_scoped_reader() {
    let mut fixture = RegisteredCase::new(&vec![0x71; 1024]);
    let resources =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case)
            .prepare(&fixture.source.id, false)
            .unwrap();
    assert_eq!(resources.binding().capture().source, fixture.reference);
    assert_eq!(resources.media().len(), 1);
    assert_eq!(resources.media()[0].revision(), &fixture.reference);
    assert_eq!(resources.media()[0].source_logical_length(), 1024);
    assert_eq!(resources.media()[0].binding(), resources.binding());
    let parent = resources.single_parent().unwrap();
    let identity = hex::decode(resources.binding().scope_fingerprint()).unwrap();
    assert_eq!(parent.identity.sha256().as_slice(), identity);
    let mut bytes = [0; 512];
    parent.provider.read_exact_at(0, &mut bytes).unwrap();
    assert_eq!(bytes, [0x71; 512]);
    fixture.replace_revision();
    assert!(resources.validate().is_err());
    assert!(parent.provider.read_exact_at(0, &mut bytes).is_err());
}

#[test]
fn preflight_cache_checks_the_registered_backing_identity() {
    let mut fixture = RegisteredCase::new(&vec![0x71; 1024]);
    let mut service =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case);
    service.preflight(&fixture.source.id).unwrap();
    service.preflight(&fixture.source.id).unwrap();
    std::fs::write(&fixture.source.source_path, vec![0x17; 1024]).unwrap();
    assert!(service.preflight(&fixture.source.id).is_err());
    assert!(service.prepare(&fixture.source.id, false).is_err());
}

#[test]
fn preflight_reader_rejects_a_revision_change_after_resolving_the_input() {
    let fixture = RegisteredCase::new(&vec![0x71; 1024]);
    let scope = evidence_access::source_runtime::media::catalog_scope(
        &fixture.connection,
        fixture.root.path(),
        &fixture.reference,
    )
    .unwrap();
    let context = super::EvidenceContext::new(
        &fixture.case.0,
        &fixture.source.source_path,
        &fixture.source.kind,
        scope,
    );
    assert!(context.reader().is_ok());
    fixture.replace_revision();
    assert!(context.reader().is_err());
}

#[test]
fn direct_ntfs_parent_preserves_the_bound_identity_and_generated_layout() {
    let mut bytes = direct_ntfs();
    bytes[28..32].copy_from_slice(&649216u32.to_le_bytes());
    let backup = bytes[..512].to_vec();
    bytes[64 * 512..65 * 512].copy_from_slice(&backup);
    let mut fixture = RegisteredCase::new(&bytes);
    let resources =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case)
            .prepare(&fixture.source.id, true)
            .unwrap();
    let parent = resources.single_parent().unwrap();
    assert_eq!(parent.provider.len(), 1024 * 1024 + 65 * 512);
    let provenance = parent.derived_ntfs.as_ref().unwrap();
    assert_eq!(provenance.source_media_bytes, bytes.len() as u64);
    assert_eq!(provenance.source_volume_offset, 0);
    assert_eq!(provenance.source_volume_bytes, 65 * 512);
    assert_eq!(provenance.guest_partition_offset, 1024 * 1024);
    assert!(provenance.boot_repair_required);
    let mut mbr = [0; 512];
    parent.provider.read_exact_at(0, &mut mbr).unwrap();
    assert_eq!(mbr[450], 7);
    fixture.replace_revision();
    assert!(parent.provider.read_exact_at(0, &mut mbr).is_err());
    assert!(parent
        .provider
        .read_exact_at(1024 * 1024, &mut mbr)
        .is_err());
}

#[test]
fn cow_cache_and_overlay_reads_validate_the_prepared_source() {
    let mut fixture = RegisteredCase::new(&vec![0x71; 256 * 1024]);
    let resources =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case)
            .prepare(&fixture.source.id, false)
            .unwrap();
    let parent = resources.single_parent().unwrap();
    let cached = CowDisk::create(
        &fixture.root.path().join("cached.cow"),
        parent.provider.clone(),
        parent.identity.clone(),
        CowDiskConfig::default(),
    )
    .unwrap();
    let overlay = CowDisk::create(
        &fixture.root.path().join("overlay.cow"),
        parent.provider.clone(),
        parent.identity.clone(),
        CowDiskConfig::default(),
    )
    .unwrap();
    let mut bytes = [0; 8];
    cached.read_exact_at(0, &mut bytes).unwrap();
    cached.read_exact_at(0, &mut bytes).unwrap();
    assert_eq!(bytes, [0x71; 8]);
    overlay.write_all_at(0, &vec![0x4b; 64 * 1024]).unwrap();
    overlay.read_exact_at(0, &mut bytes).unwrap();
    assert_eq!(bytes, [0x4b; 8]);
    fixture.replace_revision();
    assert!(cached.validate_read_scope().is_err());
    assert!(cached.read_exact_at(0, &mut bytes).is_err());
    assert!(overlay.read_exact_at(0, &mut bytes).is_err());
    assert!(overlay.write_all_at(0, &vec![0x32; 64 * 1024]).is_err());
}

#[test]
fn cow_cache_checks_live_backing_changes_without_a_database_revision() {
    let mut fixture = RegisteredCase::new(&vec![0x71; 256 * 1024]);
    let resources =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case)
            .prepare(&fixture.source.id, false)
            .unwrap();
    let parent = resources.single_parent().unwrap();
    let disk = CowDisk::create(
        &fixture.root.path().join("cached.cow"),
        parent.provider.clone(),
        parent.identity.clone(),
        CowDiskConfig::default(),
    )
    .unwrap();
    let mut bytes = [0; 8];
    disk.read_exact_at(0, &mut bytes).unwrap();
    std::fs::write(&fixture.source.source_path, vec![0x17; 256 * 1024]).unwrap();
    assert!(disk.read_exact_at(0, &mut bytes).is_err());
}

#[test]
fn direct_ntfs_admission_requires_recovery_media() {
    let mut bytes = direct_ntfs();
    let backup = bytes[..512].to_vec();
    bytes[64 * 512..65 * 512].copy_from_slice(&backup);
    let mut fixture = RegisteredCase::new(&bytes);
    let mut service =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case);
    let error = match service.prepare(&fixture.source.id, false) {
        Ok(_) => panic!("direct volume requires recovery media"),
        Err(error) => error,
    };
    assert!(matches!(
        error,
        EmulationPlanError::DirectVolumeRecoveryRequired
    ));
    assert!(matches!(
        error.category(),
        domain::error::ErrorCategory::Unsupported
    ));
}

#[test]
fn emulation_preparation_checks_case_membership() {
    let mut fixture = RegisteredCase::new(&vec![0; 1024]);
    let foreign = domain::CaseId(uuid::Uuid::new_v4().to_string());
    assert!(
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &foreign)
            .prepare(&fixture.source.id, false)
            .is_err()
    );
}

#[test]
fn emulation_preparation_rejects_a_revision_published_after_source_lookup() {
    let mut fixture = RegisteredCase::new(&vec![0x71; 1024]);
    let published = concurrent_revision::replace_before_revision_query(&mut fixture);
    let prepared =
        EmulationService::new(&mut fixture.connection, fixture.root.path(), &fixture.case)
            .prepare(&fixture.source.id, false);
    assert!(published.load(std::sync::atomic::Ordering::Acquire));
    assert!(prepared.is_err());
    assert!(fixture
        .connection
        .with_read_snapshot(|_| Ok::<_, persistence_sqlite::DbError>(()))
        .is_ok());
}

fn direct_ntfs() -> Vec<u8> {
    let mut bytes = vec![0; 128 * 512];
    bytes[3..11].copy_from_slice(b"NTFS    ");
    bytes[11..13].copy_from_slice(&512u16.to_le_bytes());
    bytes[13] = 8;
    bytes[40..48].copy_from_slice(&64u64.to_le_bytes());
    bytes[48..56].copy_from_slice(&2u64.to_le_bytes());
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    bytes
}
