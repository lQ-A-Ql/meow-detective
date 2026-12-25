use std::{fs::File, path::PathBuf, sync::atomic::AtomicBool};

use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent},
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use crate::fixture::Fixture;

pub fn source(fixture: &mut Fixture) -> SourceCaptureRef {
    source_profile(fixture, "raid1", 2)
}

pub fn source_profile(fixture: &mut Fixture, profile: &str, count: usize) -> SourceCaptureRef {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-pool")
        .join(profile);
    let paths = (0..count)
        .map(|index| {
            let path = fixture
                .root
                .path()
                .join(format!("btrfs-member-{index}.raw"));
            std::io::copy(
                &mut flate2::read::GzDecoder::new(
                    File::open(fixtures.join(format!("member-{index}.raw.gz"))).unwrap(),
                ),
                &mut File::create(&path).unwrap(),
            )
            .unwrap();
            path
        })
        .collect::<Vec<_>>();
    let cancel = AtomicBool::new(false);
    let collection = evidence_access::datasource_service::ImageCollectionPlan::prepare(
        &paths
            .iter()
            .map(|path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(
                    path,
                    DataSourceKind::Raw,
                )
            })
            .collect::<Vec<_>>(),
        &cancel,
    )
    .unwrap();
    let plan = &collection.btrfs_pools()[0];
    let inputs = plan
        .members
        .iter()
        .enumerate()
        .map(|(index, member)| {
            let content = member.content.physical_manifest().unwrap();
            let source = DataSource {
                id: DataSourceId(format!("btrfs-parent-{index}")),
                name: format!("Btrfs physical member {index}"),
                kind: DataSourceKind::Raw,
                source_path: PathBuf::from(&content.source_path),
                imported_at: chrono::Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            };
            let mut storage = persistence_source::control::source_storage(&source.id.0, None, None);
            storage.import_state = "ready".into();
            DataSourceRepo::new(&fixture.connection)
                .insert_with_storage(&fixture.case_id, &source, &storage)
                .unwrap();
            content.validate_snapshot(&cancel).unwrap();
            let reference = SourceRevisionRepo::new(&fixture.connection)
                .bind(
                    &fixture.case_id.0,
                    &source.id.0,
                    &SourceRevisionContent::observed(
                        AcquisitionId(format!("btrfs-member-{index}")),
                        content.logical_size,
                        Some(content.metadata_identity()),
                    ),
                    true,
                )
                .unwrap();
            let control =
                persistence_source::control::open_source_db(fixture.root.path(), &source.id)
                    .unwrap();
            persistence_source::repositories::DataSourceRepo::new(&control)
                .upsert_source_local_metadata(&fixture.case_id, &source)
                .unwrap();
            evidence_access::source_runtime::persist_registered_content(
                &control, &reference, content,
            )
            .unwrap();
            reference
        })
        .collect::<Vec<_>>();
    let source = source_reconstruction::cluster_service::materialize_btrfs_pool_with_guard(
        &mut fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        plan,
        &inputs,
        &cancel,
        None,
        None,
    )
    .unwrap();
    let (reference, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &source.id.0)
        .unwrap();
    SourceCaptureRef::new(reference, content.acquisition_id).unwrap()
}
