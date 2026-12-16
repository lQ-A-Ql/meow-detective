use crate as structure_runtime;
use persistence_sqlite::CaseReadAccess as _;
use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{canonical_identity, SourceCaptureRef, StructureGoal, StructureRequest};
use import_core::import_analysis::ImportAnalysisMode;
use structure_runtime::structure_runtime::{
    frontier::{CapabilityEntry, CapabilityIndex, Frontier},
    native_catalog::{published_source_seed, register_published_catalog},
    native_processing::{
        register_selected_native_processing, NativeProcessingSelection, NATIVE_PROCESSING_ADAPTER,
    },
    source_scope_id, ActivityDefinition, BindingContext, BindingDecision, ExecutableRegistry,
    NativeActivityResult, RuntimeError, SourceBindingQueries,
};

use super::catalog_fixture::Fixture;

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
    let query = fixture.request(request.source_scope.clone());
    let scope = source_scope_id(&query).unwrap();
    let input = published_source_seed(&fixture.connection, capture, &scope).unwrap();
    let mut registry = ExecutableRegistry::new(4).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let operations = registry.matching(&input);
    assert_eq!(operations.len(), 1);
    let admitted = query
        .source_scope
        .iter()
        .map(|capture| {
            (
                canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect();
    let capabilities = CapabilityIndex::new(8).unwrap();
    let BindingDecision::Bound(mut activities) = operations[0]
        .bind(&BindingContext {
            request: &query,
            changed: &input,
            capabilities: &capabilities,
            admitted_captures: &admitted,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("published catalog query must bind the registered source")
    };
    assert_eq!(activities.len(), 1);
    let activity = activities.remove(0);
    let owner = fixture.running(
        &query,
        &format!("processing-catalog-{}", capture.source.source_id),
    );
    fixture.admit(&owner, &activity);
    let mut output = fixture
        .execute(&registry, &query, &owner, &activity)
        .unwrap();
    output.validate(&activity).unwrap();
    assert!(matches!(&output.native,
        Some(NativeActivityResult::PublishedCatalog(result)) if result.capture == *capture));
    assert_eq!(output.capabilities.len(), 1);
    output.capabilities.remove(0)
}

pub fn registry(mode: ImportAnalysisMode, max_workers: Option<usize>) -> ExecutableRegistry {
    registry_for_selection(mode, max_workers, NativeProcessingSelection::All)
}

pub fn registry_for_selection(
    mode: ImportAnalysisMode,
    max_workers: Option<usize>,
    selection: NativeProcessingSelection,
) -> ExecutableRegistry {
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: mode,
            max_workers,
            projection_policy: Default::default(),
        },
        selection,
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
            source_queries: None,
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

pub fn bound_with_published(
    fixture: &Fixture,
    registry: &ExecutableRegistry,
    kind: &str,
    request: &StructureRequest,
    entry: &CapabilityEntry,
    owner: &domain::structure::RunOwner,
) -> ActivityDefinition {
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    let mut frontier = Frontier::new(8).unwrap();
    capabilities
        .prepare_batch(std::slice::from_ref(entry), &mut frontier)
        .unwrap()
        .publish();
    let captures = request
        .source_scope
        .iter()
        .map(|capture| {
            (
                canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect();
    let target_ids = BTreeSet::new();
    let BindingDecision::Bound(mut activities) = registry
        .get(NATIVE_PROCESSING_ADAPTER, &format!("process-{kind}"))
        .unwrap()
        .bind(&BindingContext {
            request,
            changed: entry,
            capabilities: &capabilities,
            admitted_captures: &captures,
            source_queries: Some(&SourceBindingQueries {
                connection: fixture.connection.read(),
                case_root: fixture.root.path(),
                owner,
                cancel: &fixture.cancel,
                target_ids: &target_ids,
            }),
        })
        .unwrap()
    else {
        panic!("published capability must bind native processing");
    };
    assert_eq!(activities.len(), 1);
    activities.remove(0)
}

pub fn graph_count(fixture: &Fixture, capture: &SourceCaptureRef) -> u64 {
    let connection = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &domain::DataSourceId(capture.source.source_id.clone()),
    )
    .unwrap();
    persistence_source::repositories::graph_repo::GraphRepo::new(&connection)
        .get_snapshot(&fixture.case_id.0)
        .unwrap()
        .total_nodes
}

pub fn catalog_with_inputs(
    fixture: &mut Fixture,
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
    let config =
        import_core::import_precheck::ImportSourceConfig::from_registered(&source, platform, None)
            .unwrap();
    import_core::native_catalog_service::build_native_catalog(
        import_core::native_catalog_service::NativeCatalogRequest {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            case_id: &fixture.case_id,
            source: &source,
            job_id: &fixture.job_id,
            import_config: config,
            input_policy: import_core::native_catalog_service::CatalogInputPolicy::Observe(
                domain::structure::AcquisitionId(source.id.0.clone()),
            ),
            cancel: &fixture.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        },
    )
    .unwrap()
    .capture
}
