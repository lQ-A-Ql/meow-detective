use crate::tests::mount_service::{concurrent_revision, registered_case::RegisteredCase};

use persistence_sqlite::CaseReadAccess;

use super::MountService;

#[test]
fn physical_provider_reads_the_prepared_source_and_rejects_a_new_revision() {
    let fixture = RegisteredCase::new(&vec![0x35; 1024]);
    let prepared = MountService::new(&mut fixture.readonly(), fixture.root.path(), &fixture.case)
        .physical(&domain::DataSourceId(fixture.reference.source_id.clone()))
        .unwrap();
    assert_eq!(prepared.binding().capture().source, fixture.reference);
    let mut bytes = [0; 512];
    prepared.provider.read_exact_at(0, &mut bytes).unwrap();
    assert_eq!(bytes, [0x35; 512]);
    fixture.replace_revision();
    assert!(prepared.validate().is_err());
    assert!(prepared.device().is_err());
    assert!(prepared.provider.read_exact_at(0, &mut bytes).is_err());
}

#[test]
fn physical_device_uses_the_prepared_geometry() {
    let fixture = RegisteredCase::new(&vec![0x35; 1024]);
    let device = MountService::new(&mut fixture.readonly(), fixture.root.path(), &fixture.case)
        .physical(&fixture.source.id)
        .unwrap()
        .device()
        .unwrap();
    assert_eq!(device.geometry().block_count(), 2);
}

#[test]
fn physical_preparation_rejects_a_source_from_another_case() {
    let fixture = RegisteredCase::new(&vec![0; 1024]);
    let foreign = domain::CaseId(uuid::Uuid::new_v4().to_string());
    assert!(
        MountService::new(&mut fixture.readonly(), fixture.root.path(), &foreign)
            .physical(&fixture.source.id)
            .is_err()
    );
}

#[test]
fn physical_preparation_rejects_an_unregistered_backing_replacement() {
    let fixture = RegisteredCase::new(&vec![0x35; 1024]);
    std::fs::write(&fixture.source.source_path, vec![0x53; 1024]).unwrap();
    assert!(
        MountService::new(&mut fixture.readonly(), fixture.root.path(), &fixture.case)
            .physical(&fixture.source.id)
            .is_err()
    );
}

#[test]
fn physical_preparation_rejects_a_revision_published_after_source_lookup() {
    let fixture = RegisteredCase::new(&vec![0x35; 1024]);
    let mut reader = fixture.readonly();
    let published = concurrent_revision::replace_before_revision_query(&fixture, &mut reader);
    let prepared = MountService::new(&mut reader, fixture.root.path(), &fixture.case)
        .physical(&fixture.source.id);
    assert!(published.load(std::sync::atomic::Ordering::Acquire));
    assert!(prepared.is_err());
    assert!(reader.is_autocommit());
}
