use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    structure::{
        canonical_identity, CapabilityKind, RunState, StructureBootstrapResult, StructureGoal,
        StructureGoalFailure, StructureInputRef, StructureSubmission, TargetFailure, TargetStatus,
    },
    DataSourceId, DataSourceKind, DataSourcePlatform,
};
use evidence_access::datasource_service::{
    self, ImageCollectionPlan, ImageFilesystemSource, LvmDiscoverySource,
};
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::{
    native_discovery::{NativeObservationKind, NativeObservationResult, STORAGE_MEMBER_ROLE},
    CapabilityEntry,
};

#[path = "support/unified_import_fixture.rs"]
mod unified_import;

fn workspace() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/lvm-source-isolation");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn native_pvs(primary: &Path, supplementary: &Path) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    for (path, index) in [(primary, 1), (supplementary, 0)] {
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(fixtures.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(path).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn source_local_expansion_does_not_scan_a_neighboring_pv_image() {
    let root = workspace();
    let primary = root.path().join("primary.raw");
    let neighbor = root.path().join("neighbor.raw");
    native_pvs(&primary, &neighbor);
    let mut reader = evidence_core::RawImageReader::open(&primary).unwrap();
    let mut probe = datasource_service::detect_image_filesystem(&mut reader).unwrap();
    datasource_service::expand_lvm_pool_candidates(&mut probe, &primary, &DataSourceKind::Raw);
    assert!(probe
        .candidates
        .iter()
        .all(|candidate| candidate.source != ImageFilesystemSource::LvmLogicalVolume));
    assert!(probe
        .warnings
        .iter()
        .any(|warning| warning.contains("skipping incomplete")));
    assert!(probe
        .warnings
        .iter()
        .all(|warning| !warning.contains(neighbor.to_string_lossy().as_ref())));
}

#[test]
fn ordinary_import_does_not_consume_a_case_registered_supplementary_pv() {
    let root = workspace();
    let primary = root.path().join("primary.raw");
    let supplementary = root.path().join("other-source.raw");
    native_pvs(&primary, &supplementary);
    let canonical_primary = primary.canonicalize().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let sources = vec![
        LvmDiscoverySource::new(&primary, DataSourceKind::Raw),
        LvmDiscoverySource::new(&supplementary, DataSourceKind::Raw),
    ];
    let plan = ImageCollectionPlan::prepare(&sources, &cancel).unwrap();
    assert_eq!(plan.logical_volume_candidates().len(), 1);

    let case =
        app_services::case_service::create_case(root.path(), "LVM source isolation", None).unwrap();
    let mut connection = case.write_session().unwrap();
    let unrelated = datasource_service::attach_data_source(
        &*connection,
        &case.meta.id,
        "Unrelated PV",
        &supplementary,
        DataSourceKind::Raw,
        DataSourcePlatform::Linux,
    )
    .unwrap();
    let unrelated_storage = DataSourceRepo::new(&*connection)
        .find_storage(&unrelated.id)
        .unwrap()
        .unwrap();
    let job = JobRepo::new(&*connection)
        .create(&case.meta.id.0, "Source isolation")
        .unwrap();
    let config = import_core::import_precheck::prepare_import_source_config_from_path(
        &primary.to_string_lossy(),
        DataSourcePlatform::Linux,
    )
    .unwrap();
    assert!(config.collection_plan.is_none());
    let outcome = unified_import::execute_terminal(
        &mut connection,
        &case.meta.id,
        &case.case_root,
        config,
        &job,
        unified_import::ImportSettings {
            cancel: &cancel,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        },
    )
    .unwrap();
    assert_eq!(outcome.state, RunState::Partial);
    assert_eq!(outcome.job.status, "completed");
    assert_eq!(outcome.job.failed_count, 1);
    assert!(outcome.job.partial);
    let registered = DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap();
    assert_eq!(registered.len(), 2);
    assert!(registered
        .iter()
        .all(|source| source.kind == DataSourceKind::Raw));
    let source = registered
        .into_iter()
        .find(|source| source.source_path == canonical_primary)
        .unwrap();
    assert_ne!(source.id, unrelated.id);
    let failure = assert_missing_catalog_goal(&*connection, &outcome, &source.id);
    assert_native_probe(&*connection, &case.case_root, &outcome, &source.id);
    let storage = DataSourceRepo::new(&*connection)
        .find_storage(&source.id)
        .unwrap()
        .unwrap();
    assert_eq!(storage.import_state, "failed");
    assert_eq!(
        storage.last_error,
        Some(
            import_core::native_catalog_service::NativeCatalogError::TargetFailure(failure)
                .to_string()
        )
    );
    assert_eq!(
        DataSourceRepo::new(&*connection)
            .find_storage(&unrelated.id)
            .unwrap()
            .unwrap(),
        unrelated_storage
    );
    let operation = StorageControlRepo::new(&*connection)
        .find_operation(
            &import_core::native_catalog_service::source_import_operation_id(&source.id, &job),
        )
        .unwrap()
        .unwrap();
    assert_eq!(operation.state, StorageOperationState::Failed);
    assert!(operation.expected_batch_digest.is_none());
    assert!(operation.last_error_code.is_some());
    assert!(StorageControlRepo::new(&*connection)
        .list_open_operations(&case.meta.id.0)
        .unwrap()
        .iter()
        .all(|operation| operation.source_id.as_deref() != Some(source.id.0.as_str())));
    assert!(CatalogPublicationRepo::new(&*connection)
        .find(&source.id)
        .unwrap()
        .is_none());
    assert!(SourceRevisionRepo::new(&*connection)
        .inputs(&case.meta.id.0, &source.id.0)
        .unwrap()
        .is_empty());
    assert!(
        persistence_source::runtime::open_source_read_only(&case.case_root, &source.id.0,).is_err()
    );
}

fn assert_missing_catalog_goal(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    outcome: &unified_import::ImportOutcome,
    source: &DataSourceId,
) -> TargetFailure {
    let runs = StructureRunRepo::new(connection);
    let run = runs.get(&outcome.owner.key).unwrap().unwrap();
    assert_eq!(run.state, RunState::Partial);
    let submission: StructureSubmission =
        serde_json::from_value(run.registration.request.payload).unwrap();
    let input = submission
        .inputs
        .iter()
        .find(|input| input.source_id() == source.0)
        .unwrap();
    let StructureInputRef::Intake { intake } = input else {
        panic!("the incomplete PV must retain its authorized input");
    };
    let stored = StructureRunInputRepo::new(connection)
        .find(&outcome.owner, &intake.ticket_id)
        .unwrap()
        .unwrap();
    let StructureBootstrapResult::Observed { receipt } = stored.result else {
        panic!("the incomplete PV must preserve its actual observation");
    };
    receipt.validate().unwrap();
    assert_eq!(receipt.capture.source.source_id, source.0);
    assert_eq!(receipt.capture.acquisition_id, intake.acquisition_id);
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
    let consumer = canonical_identity("source-capture-v1", &receipt.capture).unwrap();
    let goals = runs
        .goal_results(&outcome.owner.key, &outcome.owner.attempt_id)
        .unwrap();
    let inventory = goals
        .iter()
        .find(|goal| goal.goal == StructureGoal::Inventory && goal.consumer_id == consumer)
        .unwrap();
    assert_eq!(inventory.status, TargetStatus::Verified, "{goals:?}");
    assert!(!inventory.evidence_ids.is_empty());
    let analysis = goals
        .iter()
        .filter(|goal| goal.goal == StructureGoal::Analyze)
        .collect::<Vec<_>>();
    let [analysis] = analysis.as_slice() else {
        panic!("one source must have one analysis outcome: {goals:?}");
    };
    assert_eq!(analysis.consumer_id, consumer);
    assert_eq!(analysis.profile_id.as_deref(), Some("native-import"));
    assert_eq!(analysis.status, TargetStatus::NeedsEvidence);
    assert!(analysis.work_keys.is_empty());
    assert!(analysis.evidence_ids.is_empty());
    let failure = TargetFailure::MissingCapabilities {
        capabilities: std::collections::BTreeSet::from([CapabilityKind::Namespace]),
    };
    assert_eq!(
        analysis.error,
        Some(StructureGoalFailure::Target {
            failure: failure.clone(),
        })
    );
    failure
}

fn assert_native_probe(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    outcome: &unified_import::ImportOutcome,
    source: &DataSourceId,
) {
    let runs = StructureRunRepo::new(connection);
    let page = runs
        .list_activities(
            &outcome.owner.key,
            &outcome.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    assert_eq!(
        page.entries
            .iter()
            .filter(|row| row.registration.definition["kind"] == "source_bootstrap")
            .count(),
        1
    );
    let native = page
        .entries
        .iter()
        .filter(|row| row.registration.definition["kind"] != "source_bootstrap")
        .collect::<Vec<_>>();
    let [activity] = native.as_slice() else {
        panic!("the incomplete PV only supports its native probe: {page:?}");
    };
    assert_eq!(
        activity.registration.definition["work"]["adapterId"],
        "native-probe-physical"
    );
    assert_eq!(
        activity.registration.activity.state,
        domain::structure::ActivityState::Succeeded
    );
    let receipt = activity
        .registration
        .activity
        .output_receipt
        .as_deref()
        .unwrap();
    let checkpoint = runs
        .get_checkpoint(
            &outcome.owner.key,
            &outcome.owner.attempt_id,
            &activity.registration.activity.work_key,
            receipt,
        )
        .unwrap()
        .unwrap();
    assert_eq!(checkpoint.payload["nativeKind"], "observation");
    let capabilities: Vec<CapabilityEntry> =
        serde_json::from_value(checkpoint.payload["capabilities"].clone()).unwrap();
    let [member] = capabilities.as_slice() else {
        panic!("an incomplete PV cannot publish a native catalog capability");
    };
    assert_eq!(member.capability.kind, CapabilityKind::MemberMetadata);
    assert!(member.native_roles.contains(STORAGE_MEMBER_ROLE));
    let (revision, _) = SourceRevisionRepo::new(connection)
        .current(&outcome.owner.key.case_id, &source.0)
        .unwrap();
    let stored = persistence_source::analysis_results::read_analysis_result_with_scope(
        case_root,
        &revision,
        receipt,
        persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical,
    )
    .unwrap();
    assert_eq!(stored.receipt.source_revision, revision);
    let result: NativeObservationResult = serde_json::from_value(stored.output).unwrap();
    assert_eq!(result.kind, NativeObservationKind::Probe);
    assert_eq!(result.inputs.len(), 1);
    assert_eq!(result.inputs[0].capture, result.capture);
    assert_eq!(result.capture.source, revision);
    assert_eq!(
        member.capability.target_id,
        canonical_identity("source-capture-v1", &result.capture).unwrap()
    );
    assert!(result.plans.is_empty());
    assert_eq!(result.probe["catalogCandidate"], false);
    let probe: datasource_service::ImageFilesystemProbe =
        serde_json::from_value(result.probe["nativeProbe"].clone()).unwrap();
    assert!(!probe.partitions.is_empty());
    assert!(probe
        .candidates
        .iter()
        .all(|candidate| candidate.lvm_identity.is_none()));
    assert!(probe
        .partitions
        .iter()
        .all(|partition| partition.lvm_identity.is_none()));
}
