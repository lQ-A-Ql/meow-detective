use super::*;
use domain::{structure::NativeObservation, DataSource, DataSourceKind, DataSourcePlatform};
use evidence_access::datasource_service::{ImageCollectionPlan, LvmDiscoverySource};
use evidence_access::source_runtime::SourceIdentity;
use std::{fs::File, path::PathBuf, sync::Arc};

use crate::import_analysis::ImportAnalysisMode;
use crate::import_pipeline::{
    context::ImportContentKind, setup, source_revision, ImportJobOptions, JobOutcomeCounts,
};
use crate::import_precheck::{ImportSetMemberConfig, ImportSourceConfig};
use crate::native_catalog_service::{CatalogContent, CatalogCounts, CatalogHandoff};

pub(super) struct Fixture {
    pub root: tempfile::TempDir,
    pub connection: Connection,
    pub source_connection: Connection,
    pub publication: CatalogInput,
    pub reference: SourceRevisionRef,
    pub runtime: Arc<SourceRuntime>,
    pub native: Vec<NativeObservation>,
}

pub(super) struct CatalogInput {
    root: PathBuf,
    pub case_id: CaseId,
    pub source_id: DataSourceId,
    pub job_id: JobId,
    pub digest: String,
    source: DataSource,
    config: ImportSourceConfig,
    acquisition: AcquisitionId,
    logical_size: u64,
}

impl CatalogInput {
    fn context<'a>(
        &'a self,
        connection: &'a Connection,
        source_connection: Option<&'a Connection>,
        runtime: &Arc<SourceRuntime>,
        cancel: &'a Arc<AtomicBool>,
        counts: &'a mut JobOutcomeCounts,
    ) -> ImportJobContext<'a> {
        ImportJobContext {
            conn: connection,
            source_conn: source_connection,
            case_id: &self.case_id,
            case_root: &self.root,
            source_path: &self.config.source_path_display,
            job_id: &self.job_id,
            options: ImportJobOptions {
                projection_policy: Default::default(),
                event_sink: None,
                cancel_token: cancel,
                deadline_unix_ms: None,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
            },
            import_config: self.config.clone(),
            ds: Some(&self.source),
            job_repo: JobRepo::new(connection),
            counts,
            content_kind: ImportContentKind::Filesystem,
            profiler: None,
            runtime: Some(runtime.clone()),
            generation_lease: None,
        }
    }
}

pub(super) fn publish_catalog(
    publication: CatalogInput,
    connection: &Connection,
    runtime: &Arc<SourceRuntime>,
    cancel: &Arc<AtomicBool>,
    reference: &SourceRevisionRef,
) -> Result<(), CommandError> {
    let source_connection = source_kernel::source_db::open_registered_source_db(
        connection,
        &publication.root,
        &publication.source_id,
    )
    .map_err(source_kernel::connection::command_error_from_db)?;
    let mut counts = JobOutcomeCounts::default();
    let context = publication.context(
        connection,
        Some(&source_connection),
        runtime,
        cancel,
        &mut counts,
    );
    let handoff = CatalogHandoff {
        case_id: publication.case_id.0.clone(),
        source_id: publication.source_id.0.clone(),
        acquisition_id: publication.acquisition.0.clone(),
        content: CatalogContent::Filesystem,
        counts: CatalogCounts {
            files: 0,
            directories: 0,
            total_bytes: 0,
            warnings: 0,
            skipped: 0,
            failed: 0,
            incomplete_diagnostics: 0,
        },
        diagnostics: None,
        operation_id: crate::import_pipeline::source_import_operation_id(
            &publication.source_id,
            &publication.job_id,
        ),
        attempt_id: publication.job_id.0.clone(),
        batch_receipt: publication.digest.clone(),
    };
    let handoff_json = serde_json::to_string(&handoff).unwrap();
    super::publish_catalog_projection(
        &context,
        &publication.source,
        publication.logical_size,
        &publication.digest,
        &publication.acquisition,
        Some(reference),
        &handoff,
        &handoff_json,
        &infrastructure::hashing::sha256_bytes(handoff_json.as_bytes()),
        &|connection| {
            SourceRevisionRepo::new(connection)
                .require_current(reference)
                .map_err(source_kernel::connection::command_error_from_db)
        },
    )
}

pub(super) fn fixture() -> Fixture {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/source-publication");
    std::fs::create_dir_all(&target).unwrap();
    let root = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(target)
        .unwrap();
    let native_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    let paths = (0..2)
        .map(|index| {
            let path = root.path().join(format!("pv-{index}.raw"));
            let compressed = File::open(native_root.join(format!("pv-{index}.raw.gz"))).unwrap();
            std::io::copy(
                &mut flate2::read::GzDecoder::new(compressed),
                &mut File::create(&path).unwrap(),
            )
            .unwrap();
            path
        })
        .collect::<Vec<_>>();
    let sources = paths
        .iter()
        .map(|path| LvmDiscoverySource::new(path, DataSourceKind::Raw))
        .collect::<Vec<_>>();
    let cancel = Arc::new(AtomicBool::new(false));
    let collection = {
        let workspace = source_kernel::resource_budget::global_pool()
            .workspace(&cancel)
            .unwrap();
        let _resources = workspace.pool().enter();
        Arc::new(ImageCollectionPlan::prepare(&sources, &cancel).unwrap())
    };
    let native = collection
        .native_observations(&paths[1], &DataSourceKind::Raw)
        .unwrap()
        .to_vec();
    assert_eq!(native.len(), 2);
    let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&connection).unwrap();
    let case_id = CaseId(uuid::Uuid::new_v4().to_string());
    connection
        .execute(
            "INSERT INTO cases(id,name) VALUES(?1,'Native publication')",
            [&case_id.0],
        )
        .unwrap();
    let source = evidence_access::datasource_service::attach_data_source_with_storage(
        &connection,
        &case_id,
        "native-pv",
        &paths[1],
        DataSourceKind::Raw,
        DataSourcePlatform::Linux,
        None,
    )
    .unwrap();
    let source_id = source.id.clone();
    let factory = collection
        .source_factory(&paths[1], &DataSourceKind::Raw, &AtomicBool::new(false))
        .unwrap();
    let content = collection
        .source_content(&paths[1], &DataSourceKind::Raw)
        .unwrap();
    let acquisition = AcquisitionId(source_id.0.clone());
    let reference = SourceRevisionRepo::new(&connection)
        .bind(
            &case_id.0,
            &source_id.0,
            &SourceRevisionContent::observed(
                acquisition.clone(),
                factory.logical_size(),
                Some(content.metadata_identity()),
            ),
            false,
        )
        .unwrap();
    let job_id = JobRepo::new(&connection)
        .create(&case_id.0, "Native publication")
        .unwrap();
    assert!(JobRepo::new(&connection).start(&job_id).unwrap());
    let runtime = Arc::new(SourceRuntime::new(
        SourceIdentity {
            case_id: case_id.0.clone(),
            data_source_id: source_id.clone(),
            revision: reference.revision,
            source_kind: DataSourceKind::Raw,
            path: paths[1].clone(),
        },
        factory.clone(),
    ));
    let mut config =
        ImportSourceConfig::from_registered(&source, DataSourcePlatform::Linux, None).unwrap();
    config.import_set = Some(ImportSetMemberConfig {
        import_set_id: acquisition.0.clone(),
        member_index: 1,
        member_count: 2,
    });
    config.collection_plan = Some(collection);
    let mut publication = CatalogInput {
        root: root.path().into(),
        case_id,
        source_id,
        job_id,
        source,
        config,
        acquisition,
        digest: String::new(),
        logical_size: 0,
    };
    let mut counts = JobOutcomeCounts::default();
    let context = publication.context(&connection, None, &runtime, &cancel, &mut counts);
    let (source_connection, initialize) =
        setup::open_source(&context, &publication.source).unwrap();
    drop(context);
    let mut context = publication.context(
        &connection,
        Some(&source_connection),
        &runtime,
        &cancel,
        &mut counts,
    );
    crate::import_pipeline::runtime::bind_resume_view(
        &context,
        &publication.source,
        factory.as_ref(),
        initialize,
    )
    .unwrap();
    source_revision::persist_collection_content(
        &context,
        &publication.source,
        factory.as_ref(),
        &reference,
    )
    .unwrap();
    let workspace = setup::admit_workspace(&context).unwrap();
    let catalog =
        crate::native_catalog_service::build_catalog(&mut context, &publication.source).unwrap();
    source_revision::record_collection_verification(&context).unwrap();
    drop(context);
    drop(workspace);
    publication.logical_size = catalog.stats.total_size;
    publication.digest = catalog.projection_digest;
    Fixture {
        root,
        connection,
        source_connection,
        publication,
        reference,
        runtime,
        native,
    }
}

pub(super) fn assert_unpublished(connection: &Connection, reference: &SourceRevisionRef) {
    let count = persistence_sqlite::repositories::structure_observation_repo::StructureObservationRepo::new(connection)
        .count_published(reference).unwrap();
    assert_eq!(count, 0);
    for table in ["storage_objects", "storage_object_versions"] {
        let count: u64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
    }
    let operations = StorageControlRepo::new(connection)
        .list_open_operations(&reference.case_id)
        .unwrap();
    assert!(operations.iter().all(
        |operation| operation.state == StorageOperationState::Running
            && operation.expected_batch_digest.is_none()
    ));
}
