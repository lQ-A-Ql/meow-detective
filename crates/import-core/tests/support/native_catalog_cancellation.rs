use std::sync::atomic::AtomicU64;

use import_core::native_catalog_service::ImportEventSink;
use persistence_source::store::SourceBuildLayout;
use persistence_source::test_fixtures::SOURCE_GENERATION_MANIFEST_FILE;
use persistence_source::test_fixtures::SOURCE_GENERATION_SEAL_FILE;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;

use super::*;

#[derive(Clone, Copy)]
enum CancelAt {
    Projection,
    Verification,
    Verified,
}

struct CatalogCancellation<'a> {
    cancel: &'a AtomicBool,
    stage: CancelAt,
    triggered: AtomicBool,
    verified_records: AtomicU64,
}

impl<'a> CatalogCancellation<'a> {
    fn new(cancel: &'a AtomicBool, stage: CancelAt) -> Self {
        Self {
            cancel,
            stage,
            triggered: AtomicBool::new(false),
            verified_records: AtomicU64::new(0),
        }
    }
}

impl ImportEventSink for CatalogCancellation<'_> {
    fn job_progress(&self, _job: &str, _progress: u32, detail: &str) {
        let at_stage = match self.stage {
            CancelAt::Projection => detail == "Projecting queryable records...",
            CancelAt::Verification => {
                if let Some(records) = detail.strip_prefix("Verifying catalog generation: records=")
                {
                    let count = records.split_whitespace().next().unwrap().parse().unwrap();
                    self.verified_records.store(count, Ordering::Release);
                    true
                } else {
                    false
                }
            }
            CancelAt::Verified => detail == "Catalog generation verified",
        };
        if at_stage {
            self.triggered.store(true, Ordering::Release);
            self.cancel.store(true, Ordering::Release);
        }
    }

    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, _: u32) {}
    fn data_source_imported(&self, _: &str, _: &domain::source_query::DataSourceSummary, _: &str) {}
    fn import_phase_progress(&self, _: &domain::import::ImportPhaseProgress) {}
    fn import_partial_result(&self, _: &domain::import::PartialResult) {}
    fn cache_index_status(&self, _: &domain::import::IndexCacheStatus) {}
    fn job_cancellation(&self, _: &domain::import::JobCancellation) {}
}

fn cancel_catalog(fixture: &mut Fixture, stage: CancelAt) -> u64 {
    let cancel = Arc::clone(&fixture.cancel);
    let sink = CatalogCancellation::new(&cancel, stage);
    let mut request = fixture.request(fixture.observe());
    request.event_sink = Some(&sink);
    let error = build_native_catalog(request).unwrap_err();
    assert!(
        domain::error::ServiceErrorCategory::category(&error)
            == domain::error::ErrorCategory::Cancelled,
        "{error}"
    );
    assert!(sink.triggered.load(Ordering::Acquire));
    assert!(fixture.cancel.load(Ordering::Acquire));
    assert!(!fixture.connection.in_transaction());
    let operation = StorageControlRepo::new(&fixture.connection)
        .find_operation(
            &import_core::native_catalog_service::source_import_operation_id(
                &fixture.source.id,
                &fixture.job,
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(operation.state, StorageOperationState::Cancelled);
    assert_eq!(operation.last_error_code.as_deref(), Some("CANCELLED"));
    assert!(operation.expected_batch_digest.is_none());
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "cancelled"
    );
    sink.verified_records.load(Ordering::Acquire)
}

fn layout(fixture: &Fixture) -> SourceBuildLayout {
    SourceBuildLayout::for_case_source(fixture.root.path(), &fixture.source.id.0, &fixture.job.0)
        .unwrap()
}

fn large_directory() -> tempfile::TempDir {
    let workspace = repository().join("target/test-workspaces/catalog-cancellation");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    for index in 0..4_100 {
        std::fs::write(
            root.path().join(format!("entry-{index:05}.txt")),
            format!("native catalog {index}\n"),
        )
        .unwrap();
    }
    root
}

fn catalog_rows(fixture: &Fixture) -> u64 {
    let source =
        persistence_source::control::open_source_db(fixture.root.path(), &fixture.source.id)
            .unwrap();
    persistence_source::repositories::FileRepo::new(&source)
        .count_by_data_source(&fixture.source.id)
        .unwrap()
}

#[test]
fn projection_progress_cancellation_keeps_the_first_generation_unpublished() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    cancel_catalog(&mut fixture, CancelAt::Projection);
    let layout = layout(&fixture);
    assert!(catalog_rows(&fixture) > 0);
    assert!(layout.build_path().is_dir());
    assert!(!layout.published_path().exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_SEAL_FILE)
        .exists());
}

#[test]
fn native_digest_page_cancellation_keeps_a_large_catalog_unpublished() {
    let input = large_directory();
    let mut fixture = Fixture::new(input.path(), DataSourceKind::LogicalDirectory);
    let processed = cancel_catalog(&mut fixture, CancelAt::Verification);
    assert_eq!(processed, 4_096);
    assert!(catalog_rows(&fixture) > processed);
    let layout = layout(&fixture);
    assert!(!layout.published_path().exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_SEAL_FILE)
        .exists());
}

#[test]
fn cancellation_after_verification_prevents_moving_the_generation_to_its_final_path() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    cancel_catalog(&mut fixture, CancelAt::Verified);
    let layout = layout(&fixture);
    assert!(layout
        .build_path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .is_file());
    assert!(layout
        .build_path()
        .join(SOURCE_GENERATION_SEAL_FILE)
        .is_file());
    assert!(!layout.published_path().exists());
    let source =
        persistence_source::control::open_source_db(fixture.root.path(), &fixture.source.id)
            .unwrap();
    assert_eq!(
        persistence_source::control::generation_name(&source).unwrap(),
        format!("source.fjall.build.{}", fixture.job.0)
    );
}

#[test]
fn published_catalog_rebuild_is_rejected_without_mutating_generation() {
    let input = large_directory();
    let mut fixture = Fixture::new(input.path(), DataSourceKind::LogicalDirectory);
    let first = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    let published = layout(&fixture).published_path();
    let manifest = std::fs::read(published.join(SOURCE_GENERATION_MANIFEST_FILE)).unwrap();
    let seal = std::fs::read(published.join(SOURCE_GENERATION_SEAL_FILE)).unwrap();
    fixture.job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "native_catalog")
        .unwrap();
    let error = build_native_catalog(fixture.request(fixture.observe())).unwrap_err();
    assert!(matches!(
        error,
        NativeCatalogError::PublishedCatalogImmutable
    ));
    assert!(!fixture.cancel.load(Ordering::Acquire));
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "ready"
    );
    assert!(StorageControlRepo::new(&fixture.connection)
        .find_operation(
            &import_core::native_catalog_service::source_import_operation_id(
                &fixture.source.id,
                &fixture.job,
            )
        )
        .unwrap()
        .is_none());
    assert_eq!(
        std::fs::read(published.join(SOURCE_GENERATION_MANIFEST_FILE)).unwrap(),
        manifest
    );
    assert_eq!(
        std::fs::read(published.join(SOURCE_GENERATION_SEAL_FILE)).unwrap(),
        seal
    );
    let previous: persistence_source::store::SourceGenerationManifest =
        serde_json::from_slice(&manifest).unwrap();
    assert_eq!(previous, first.publication.manifest);
    assert_eq!(catalog_rows(&fixture), 4_101);
}
