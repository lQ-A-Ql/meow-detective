use std::{fs::File, path::PathBuf, sync::atomic::AtomicBool};

use app_services::cases as case_service;
use app_services::evidence::get_storage_range_plan;
use app_services::evidence::StorageRangeServiceError;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{
    storage_range::StorageRangeRequest,
    structure::{AcquisitionId, ByteRange, SourceRevisionContent},
    CaseId, DataSource, DataSourceId, DataSourceKind,
};
use evidence_access::structure_access::{plan_registered_read_operations, RegisteredMappingError};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadSession, CaseWriteSession};
use source_kernel::source_db::ActiveCase;
use source_reconstruction::storage;
use transport::CommandError;

fn request(source: &str, start: u64, length: u64) -> StorageRangeRequest {
    StorageRangeRequest {
        source_id: DataSourceId(source.into()),
        revision: 1,
        range: ByteRange::new(start, length).unwrap(),
    }
}

use testing::fixtures::workspace;

fn bare_reader() -> (CaseReadSession, tempfile::TempDir) {
    let workspace = workspace();
    let database = workspace.path().join("unmigrated.db");
    drop(CaseWriteSession::open_or_create(&database).unwrap());
    (CaseReadSession::open(&database).unwrap(), workspace)
}

fn pending_case() -> (ActiveCase, tempfile::TempDir) {
    let workspace = workspace();
    let case = case_service::create_case(workspace.path(), "Range query", None).unwrap();
    let connection = case.write_session().unwrap();
    DataSourceRepo::new(&*connection)
        .insert_with_storage(
            &case.meta.id,
            &DataSource {
                id: DataSourceId("range-source".into()),
                name: "Range source".into(),
                kind: DataSourceKind::Raw,
                source_path: workspace.path().join("source.raw"),
                imported_at: chrono::Utc::now(),
                provenance: Default::default(),
            },
            &persistence_source::control::source_storage(
                &(DataSourceId("range-source".into())).0,
                None,
                None,
            ),
        )
        .unwrap();
    drop(connection);
    (case, workspace)
}

#[test]
fn rejects_empty_source_before_database_access() {
    let (mut connection, _workspace) = bare_reader();
    let cancel = AtomicBool::new(false);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let case = CaseId("active-case".into());
    let error = get_storage_range_plan(&mut connection, &root, &case, &request("", 0, 1), &cancel)
        .unwrap_err();
    assert!(matches!(error, StorageRangeServiceError::EmptySourceId));
    assert!(matches!(error.category(), ErrorCategory::Validation));
}

#[test]
fn rejects_empty_range_at_u64_limit_before_database_access() {
    let (mut connection, _workspace) = bare_reader();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let case = CaseId("active-case".into());
    let cancel = AtomicBool::new(false);
    let error = get_storage_range_plan(
        &mut connection,
        &root,
        &case,
        &request("source", u64::MAX, 0),
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(error, StorageRangeServiceError::EmptyRange));
}

#[test]
fn enforces_active_case_membership_and_ready_publication() {
    let (case, _workspace) = pending_case();
    let mut connection = CaseReadSession::open(&case.db_path()).unwrap();
    let cancel = AtomicBool::new(false);
    for (active_case, source) in [
        (CaseId("another-case".into()), "range-source"),
        (case.meta.id.clone(), "missing-source"),
    ] {
        let error = get_storage_range_plan(
            &mut connection,
            &case.case_root,
            &active_case,
            &request(source, 0, 1),
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(error, StorageRangeServiceError::SourceNotInCase));
        assert!(matches!(error.category(), ErrorCategory::Security));
    }
    let error = get_storage_range_plan(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &request("range-source", 0, 1),
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(error, StorageRangeServiceError::SourceNotReady));
}

#[test]
fn rejects_replaced_revision_before_opening_the_source() {
    let (case, _workspace) = pending_case();
    let source = "range-source";
    {
        let connection = case.write_session().unwrap();
        let revisions = SourceRevisionRepo::new(&*connection);
        for acquisition in ["original", "replacement"] {
            revisions
                .bind(
                    &case.meta.id.0,
                    source,
                    &SourceRevisionContent::observed(AcquisitionId(acquisition.into()), 4096, None),
                    true,
                )
                .unwrap();
        }
        DataSourceRepo::new(&*connection)
            .update_import_state(&DataSourceId(source.into()), "ready", None)
            .unwrap();
    }
    let error = get_storage_range_plan(
        &mut CaseReadSession::open(&case.db_path()).unwrap(),
        &case.case_root,
        &case.meta.id,
        &request(source, 0, 512),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        StorageRangeServiceError::Database(persistence_sqlite::DbError::SourceRevisionChanged)
    ));
}

#[test]
fn cancellation_precedes_any_source_lookup() {
    let (mut connection, _workspace) = bare_reader();
    let error = get_storage_range_plan(
        &mut connection,
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        &CaseId("active-case".into()),
        &request("source", 0, 1),
        &AtomicBool::new(true),
    )
    .unwrap_err();
    assert!(matches!(error, StorageRangeServiceError::Cancelled));
    assert!(matches!(error.category(), ErrorCategory::Cancelled));
}

fn native_case() -> (ActiveCase, DataSourceId, tempfile::TempDir) {
    let workspace = workspace();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/storage-combinations/md-gpt-ext4");
    let paths = (0..2)
        .map(|index| {
            let path = workspace.path().join(format!("member-{index}.raw"));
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
    let kind = DataSourceKind::Raw;
    let members = paths
        .iter()
        .map(|path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
        })
        .collect::<Vec<_>>();
    let arrays = discover_mdraid_for_test(&members).unwrap();
    assert_eq!(arrays.len(), 1);
    let array = &arrays[0];
    let case = case_service::create_case(workspace.path(), "Native range plan", None).unwrap();
    let mut connection = case.write_session().unwrap();
    let mut inputs = Vec::new();
    for (index, content) in array.source_content.iter().enumerate() {
        let content = content.physical_manifest().unwrap();
        let id = DataSourceId(format!("physical-{index}"));
        DataSourceRepo::new(&*connection)
            .insert_with_storage(
                &case.meta.id,
                &DataSource {
                    id: id.clone(),
                    name: id.0.clone(),
                    kind: content.source_kind.clone(),
                    source_path: PathBuf::from(&content.source_path),
                    imported_at: chrono::Utc::now(),
                    provenance: Default::default(),
                },
                &persistence_source::control::source_storage(&(id.clone()).0, None, None),
            )
            .unwrap();
        let reference = SourceRevisionRepo::new(&*connection)
            .bind(
                &case.meta.id.0,
                &id.0,
                &SourceRevisionContent::observed(
                    AcquisitionId(format!("capture-{index}")),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )
            .unwrap();
        let control =
            persistence_source::SourceWriteSession::open_or_create(&case.case_root, &id).unwrap();
        evidence_access::source_runtime::persist_registered_content(&control, &reference, content)
            .unwrap();
        inputs.push(reference);
    }
    let source = storage::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        array,
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    drop(connection);
    (case, source.id, workspace)
}

#[test]
fn native_published_range_returns_complete_plan_on_a_read_only_connection() {
    let (case, source, workspace) = native_case();
    let mut connection = CaseReadSession::open(&case.db_path()).unwrap();
    let (reference, content) = SourceRevisionRepo::new(&connection)
        .current(&case.meta.id.0, &source.0)
        .unwrap();
    let cancel = AtomicBool::new(false);
    let request = request(&source.0, 7, 4093);
    let before = connection.total_changes();
    let response = get_storage_range_plan(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &request,
        &cancel,
    )
    .unwrap();
    let expected = plan_registered_read_operations(
        &connection,
        &case.case_root,
        &reference,
        ByteRange::new(7, 4093).unwrap(),
        &cancel,
    )
    .unwrap();
    assert_eq!(response.source, reference);
    let plan = response.plan;
    assert_eq!(plan, expected);
    assert!(!plan.operations.is_empty());
    let root = plan
        .operations
        .iter()
        .find(|node| node.id == plan.root_operation_id)
        .unwrap();
    assert_eq!(root.output_range, ByteRange::new(7, 4093).unwrap());
    let host_path = serde_json::to_string(&workspace.path().to_string_lossy()).unwrap();
    assert!(!serde_json::to_string(&plan)
        .unwrap()
        .contains(host_path.trim_matches('"')));
    assert_eq!(connection.total_changes(), before);
    let error = get_storage_range_plan(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &StorageRangeRequest {
            range: ByteRange::new(content.logical_size, 1).unwrap(),
            ..request
        },
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(error, StorageRangeServiceError::Range(_)));
}

#[test]
fn typed_errors_preserve_categories_and_hide_internal_paths() {
    for (mapping, expected) in [
        (RegisteredMappingError::Unsupported, "unsupported"),
        (
            RegisteredMappingError::Resource(source_kernel::resources::ResourceError::Limit {
                resource: domain::structure::ResourceKind::MappingNodes,
                required: 4097,
                limit: 4096,
            }),
            "validation",
        ),
        (RegisteredMappingError::Overflow, "internal"),
        (RegisteredMappingError::Changed, "parser"),
        (RegisteredMappingError::Cycle, "parser"),
        (
            RegisteredMappingError::Operation(
                domain::structure::OperationModelError::MissingDependency,
            ),
            "parser",
        ),
        (
            RegisteredMappingError::View(domain::structure::ViewModelError::IdentityMismatch),
            "parser",
        ),
        (
            RegisteredMappingError::Io(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "private-host-path",
            )),
            "cancelled",
        ),
        (
            RegisteredMappingError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "private-host-path",
            )),
            "security",
        ),
    ] {
        let error =
            CommandError::from_typed_service_error(StorageRangeServiceError::Mapping(mapping));
        assert_eq!(error.category, expected);
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("private-host-path"));
    }
}

fn discover_mdraid_for_test(
    sources: &[evidence_access::datasource_service::LvmDiscoverySource],
) -> Result<
    Vec<evidence_access::storage_pools::MdRaidArrayPlan>,
    evidence_access::storage_pools::MdRaidPlanError,
> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = evidence_access::datasource_service::ImageCollectionPlan::prepare(sources, &cancel)?;
    evidence_access::storage_pools::discover_mdraid_from_collection(&plan, &cancel)
}
