use std::{fs::File, path::PathBuf, sync::atomic::AtomicBool};

use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent},
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    source_revision_repo::SourceRevisionRepo,
};

use crate::fixture::Fixture;

pub fn source(fixture: &Fixture) -> SourceCaptureRef {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-pool/raid1");
    let paths = (0..2)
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
            let mut storage = DataSourceStorage::source_db(&source.id.0, None, None);
            storage.import_state = "ready".into();
            DataSourceRepo::new(&fixture.connection)
                .insert_with_storage(&fixture.case_id, &source, &storage)
                .unwrap();
            let snapshot =
                evidence_access::source_runtime::snapshot::SourceSnapshot::capture_images(&[
                    evidence_access::datasource_service::LvmDiscoverySource::new(
                        &source.source_path,
                        source.kind.clone(),
                    ),
                ])
                .unwrap();
            snapshot.validate().unwrap();
            let reference = SourceRevisionRepo::new(&fixture.connection)
                .bind(
                    &fixture.case_id.0,
                    &source.id.0,
                    &SourceRevisionContent::captured(
                        AcquisitionId(format!("btrfs-member-{index}")),
                        content.logical_size,
                        Some(snapshot.metadata_identity()),
                        content.logical_sha256.clone(),
                    ),
                    true,
                )
                .unwrap();
            let control =
                source_kernel::source_db::open_source_db(fixture.root.path(), &source.id).unwrap();
            DataSourceRepo::new(&control)
                .upsert_source_local_metadata(&fixture.case_id, &source)
                .unwrap();
            evidence_access::source_runtime::content::persist_registered_content(
                &control, &reference, content,
            )
            .unwrap();
            reference
        })
        .collect::<Vec<_>>();
    let source = source_reconstruction::cluster_service::materialize_btrfs_pool(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        plan,
        &inputs,
        &cancel,
    )
    .unwrap();
    let (reference, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &source.id.0)
        .unwrap();
    SourceCaptureRef::new(reference, content.acquisition_id).unwrap()
}
