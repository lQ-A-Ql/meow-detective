use crate::{
    import_analysis::ImportAnalysisMode,
    native_catalog_service::{published_catalog_result, NativeCatalogError},
    tests::support::native_processing::Fixture,
};
use domain::DataSourcePlatform;
use persistence_source::repositories::TimelineProjectionMetaState;
use persistence_source::repositories::TimelineProjectionRepo;
use persistence_source::store::BatchReceiptState;
use persistence_source::store::PersistMode;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::WriteAction;
use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::SourceRevisionRepo;
use structure_runtime::{
    runs::NativeProcessingKind,
    runs::{FILE_PROJECTION_KEY, GRAPH_PROJECTION_KEY},
};

#[test]
fn native_timeline_and_analysis_clone_preserve_the_published_catalog_receipt() {
    let mut fixture = Fixture::directory(DataSourcePlatform::Linux);
    fixture.write("report.txt", b"actual catalog receipt oracle\n");
    let published = fixture.publish();
    let expected = published.publication.batch_receipt.clone();
    let revision = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    let manifest_path = fixture
        .case_root
        .join("sources")
        .join(&fixture.source.id.0)
        .join(&published.publication.generation)
        .join(persistence_source::test_fixtures::SOURCE_GENERATION_MANIFEST_FILE);
    let manifest_bytes = std::fs::read(&manifest_path).unwrap();
    let mut control = SourceWriteSession::open_registered(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let projections = TimelineProjectionRepo::new(&control);
    projections.ensure_meta_table().unwrap();
    let keys = [FILE_PROJECTION_KEY, GRAPH_PROJECTION_KEY];
    for key in keys {
        assert!(projections.status(key).unwrap().is_none());
    }
    let timeline = fixture
        .run(
            NativeProcessingKind::Timeline,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert!(timeline.counts.timeline_records > 0);
    assert_eq!(timeline.details["alreadyProjected"], false);
    assert_eq!(timeline.manifest.catalog.projection_batch_digest, expected);
    let before = keys.map(|key| projections.status(key).unwrap().unwrap());
    assert!(before
        .iter()
        .all(|marker| marker.state == TimelineProjectionMetaState::Done));
    let current = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    assert!(current
        .timeline_counts_ready(&current.snapshot(), &fixture.source.id.0)
        .unwrap());
    drop(current);
    let mut staged = analysis_core::analysis_service::stage_source_generation(
        &control,
        &fixture.source.id.0,
        &fixture.cancel,
    )
    .unwrap();
    let bound_generation = staged.name().to_owned();
    let publication = control
        .with_immediate_tx(|transaction| staged.bind(transaction))
        .unwrap();
    drop(publication);
    staged.commit();
    drop(control);
    let unchanged = fixture
        .run(
            NativeProcessingKind::Timeline,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(
        unchanged.counts.timeline_records,
        timeline.counts.timeline_records
    );
    assert_eq!(unchanged.details["alreadyProjected"], true);
    assert_eq!(unchanged.manifest.catalog.projection_batch_digest, expected);
    let control = fixture.source_connection();
    assert_eq!(
        keys.map(|key| TimelineProjectionRepo::new(&control)
            .status(key)
            .unwrap()
            .unwrap()),
        before
    );
    assert_eq!(
        persistence_source::control::generation_name(&control).unwrap(),
        bound_generation
    );
    let current = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    assert!(current
        .timeline_counts_ready(&current.snapshot(), &fixture.source.id.0)
        .unwrap());
    assert_eq!(
        current
            .timeline_count_by_time(&current.snapshot(), &fixture.source.id.0, None, None)
            .unwrap(),
        timeline.counts.timeline_records
    );
    let actual = published_catalog_result(
        &fixture.connection,
        &fixture.case_root,
        &published.capture,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(actual, published);
    let catalog = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap()
    .catalog_handle(&fixture.source.id.0)
    .unwrap();
    assert_eq!(
        catalog
            .verified_catalog_manifest(&fixture.source.id.0, &fixture.cancel)
            .unwrap(),
        published.publication.manifest
    );
    let mut digest = [0; 32];
    hex::decode_to_slice(&expected, &mut digest).unwrap();
    assert!(matches!(
        catalog.batch_receipt_state(&digest).unwrap(),
        BatchReceiptState::Present { .. }
    ));
    assert_eq!(std::fs::read(&manifest_path).unwrap(), manifest_bytes);
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap(),
        revision
    );
}

#[test]
fn timeline_rebuild_requires_the_current_generation_completion_marker() {
    let mut fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("report.txt", b"actual timeline replacement evidence\n");
    fixture.publish();
    let first = fixture
        .run(
            NativeProcessingKind::Timeline,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert!(first.counts.timeline_records > 0);
    let control = fixture.source_connection();
    let markers = [FILE_PROJECTION_KEY, GRAPH_PROJECTION_KEY].map(|key| {
        TimelineProjectionRepo::new(&control)
            .status(key)
            .unwrap()
            .unwrap()
    });
    let artifacts = fixture
        .run(
            NativeProcessingKind::Artifacts,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(artifacts.counts.timeline_records, 0);
    assert_eq!(
        [FILE_PROJECTION_KEY, GRAPH_PROJECTION_KEY].map(|key| TimelineProjectionRepo::new(
            &control
        )
        .status(key)
        .unwrap()
        .unwrap()),
        markers
    );
    let native = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    assert!(native
        .timeline_projection_state(&native.snapshot(), &fixture.source.id.0)
        .unwrap()
        .is_none());
    drop(native);
    let rebuilt = fixture
        .run(
            NativeProcessingKind::Timeline,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(rebuilt.details["alreadyProjected"], false);
    assert_eq!(
        rebuilt.counts.timeline_records,
        first.counts.timeline_records
    );
    let native = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    native
        .require_timeline_projection_complete(&native.snapshot(), &fixture.source.id.0)
        .unwrap();
}

#[test]
fn a_manifest_without_its_physical_batch_receipt_is_rejected() {
    let mut fixture = Fixture::directory(DataSourcePlatform::Linux);
    fixture.write("report.txt", b"actual catalog receipt oracle\n");
    let published = fixture.publish();
    let mut digest = [0; 32];
    hex::decode_to_slice(&published.publication.batch_receipt, &mut digest).unwrap();
    let native = persistence_source::runtime::open_source_read_write(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    native
        .source_store()
        .database()
        .write_batch(
            &[WriteAction::Delete {
                keyspace: KeyspaceName::Batches,
                key: [b"batch/blake3-v1/".as_slice(), digest.as_slice()].concat(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    assert_eq!(
        native
            .source_store()
            .database()
            .batch_receipt_state_for_digest(&digest)
            .unwrap(),
        BatchReceiptState::Missing
    );
    assert!(matches!(
        published_catalog_result(
            &fixture.connection,
            &fixture.case_root,
            &published.capture,
            &fixture.cancel,
        ),
        Err(NativeCatalogError::CatalogResultChanged)
    ));
}
