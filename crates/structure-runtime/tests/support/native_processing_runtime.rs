use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    canonical_identity, SourceCaptureRef, StructureAttemptRef, StructureGoal, StructureRequest,
};
use import_core::import_analysis::ImportAnalysisMode;
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;
use structure_runtime::structure_runtime::{
    frontier::{CapabilityEntry, CapabilityIndex},
    native_catalog::published_namespace_seed,
    native_discovery::native_source_seed,
    native_processing::{register_native_processing, NATIVE_PROCESSING_ADAPTER},
    source_scope_id, ActivityDefinition, ActivitySubject, BindingContext, BindingDecision,
    ExecutableRegistry, RuntimeError,
};

use crate::fixture::Fixture;

pub fn request(fixture: &Fixture, capture: &SourceCaptureRef) -> StructureRequest {
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    request
}

pub fn seed(
    fixture: &Fixture,
    request: &StructureRequest,
    capture: &SourceCaptureRef,
) -> CapabilityEntry {
    let scope = source_scope_id(request).unwrap();
    let native = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &capture.source.source_id,
    )
    .unwrap();
    let manifest = native
        .verified_catalog_manifest(&capture.source.source_id, &fixture.cancel)
        .unwrap();
    let input = native_source_seed(&fixture.connection, capture, &scope).unwrap();
    let proof = SnapshotAnalysisSession::acquire(
        fixture.root.path(),
        &capture.source,
        ActivitySubject::Source {
            capture: capture.clone(),
        }
        .identity()
        .unwrap(),
        BTreeSet::from([input.capability.id]),
        StructureAttemptRef {
            attempt_id: "processing-seed".into(),
            owner: "processing-seed-owner".into(),
        },
        "published-catalog".into(),
        "native-processing-tests-v1".into(),
    )
    .unwrap()
    .seal(&manifest)
    .unwrap();
    published_namespace_seed(
        &fixture.connection,
        fixture.root.path(),
        capture,
        &scope,
        &proof,
        &fixture.cancel,
    )
    .unwrap()
}

pub fn registry(mode: ImportAnalysisMode, max_workers: Option<usize>) -> ExecutableRegistry {
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_processing(
        &mut registry,
        vec![],
        mode,
        max_workers,
        Default::default(),
        None,
    )
    .unwrap();
    registry
}

pub fn bind(
    registry: &ExecutableRegistry,
    kind: &str,
    request: &StructureRequest,
    entry: &CapabilityEntry,
    capture: &SourceCaptureRef,
) -> BindingDecision {
    try_bind(registry, kind, request, entry, capture).unwrap()
}

pub fn try_bind(
    registry: &ExecutableRegistry,
    kind: &str,
    request: &StructureRequest,
    entry: &CapabilityEntry,
    capture: &SourceCaptureRef,
) -> Result<BindingDecision, RuntimeError> {
    let captures = BTreeMap::from([(
        canonical_identity("source-capture-v1", capture).unwrap(),
        capture.clone(),
    )]);
    let capabilities = CapabilityIndex::new(32).unwrap();
    registry
        .get(NATIVE_PROCESSING_ADAPTER, &format!("process-{kind}"))
        .unwrap()
        .bind(&BindingContext {
            request,
            changed: entry,
            capabilities: &capabilities,
            admitted_captures: &captures,
        })
}

pub fn bound(
    registry: &ExecutableRegistry,
    kind: &str,
    request: &StructureRequest,
    entry: &CapabilityEntry,
    capture: &SourceCaptureRef,
) -> ActivityDefinition {
    let BindingDecision::Bound(mut activities) = bind(registry, kind, request, entry, capture)
    else {
        panic!("native processing must bind the actual catalog")
    };
    assert_eq!(activities.len(), 1);
    activities.remove(0)
}

pub fn graph_count(fixture: &Fixture, capture: &SourceCaptureRef) -> u64 {
    let connection = source_kernel::source_db::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &domain::DataSourceId(capture.source.source_id.clone()),
    )
    .unwrap();
    connection
        .query_row("SELECT COUNT(*) FROM graph_nodes", [], |row| row.get(0))
        .unwrap()
}

pub fn catalog_with_inputs(
    fixture: &Fixture,
    name: &str,
    platform: domain::DataSourcePlatform,
    files: &[(&str, &[u8])],
) -> SourceCaptureRef {
    let path = fixture.root.path().join(name);
    std::fs::create_dir(&path).unwrap();
    for (name, bytes) in files {
        let file = path.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    let config = import_core::import_precheck::prepare_import_source_config_with_kind(
        path.to_str().unwrap(),
        platform,
        None,
        Some(domain::DataSourceKind::LogicalDirectory),
    )
    .unwrap();
    let source = evidence_access::datasource_service::attach_data_source_with_storage(
        &fixture.connection,
        &fixture.case_id,
        name,
        &path,
        domain::DataSourceKind::LogicalDirectory,
        platform,
        None,
    )
    .unwrap();
    import_core::native_catalog_service::build_native_catalog(
        import_core::native_catalog_service::NativeCatalogRequest {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            case_id: &fixture.case_id,
            source: &source,
            job_id: &fixture.job_id,
            import_config: config,
            input_policy: import_core::native_catalog_service::CatalogInputPolicy::Observe(
                domain::structure::AcquisitionId(source.id.0.clone()),
            ),
            cancel: &fixture.cancel,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        },
    )
    .unwrap()
    .capture
}
