use super::catalog_fixture;
use crate as structure_runtime;
use crate::tests::capability_index_test_ext;
use crate::tests::discovery_fixture as fixture;

use std::{collections::BTreeMap, sync::Mutex};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{canonical_identity, StructureBootstrapSourceKind};
use evidence_access::datasource_service::{
    FrozenCollectionSource, ImageCollectionCatalogSnapshot, ImageCollectionPlan,
    ImageFilesystemProbe,
};
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::{
    frontier::{CapabilityEntry, CapabilityIndex},
    native_catalog::{register_native_catalog, NativeCatalogInput},
    native_discovery::{
        native_source_seed, register_native_discovery, BLUESTORE_CANDIDATE_ROLE,
        FILESYSTEM_CANDIDATE_ROLE,
    },
    run, source_scope_id, BindingContext, BindingDecision, ExecutableRegistry,
    NativeActivityResult, RuntimeReport, RuntimeStart,
};

static NATIVE_BUDGET: Mutex<()> = Mutex::new(());

fn discover(
    fixture: &mut catalog_fixture::Fixture,
    captures: Vec<domain::structure::SourceCaptureRef>,
    name: &str,
) -> (
    domain::structure::StructureRequest,
    domain::structure::RunOwner,
    RuntimeReport,
) {
    let mut request = fixture.request(captures);
    request.resource_policy.bytes = 512 * 1024 * 1024;
    request.resource_policy.active_work_items = 256;
    let owner = fixture.running(&request, name);
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    (request, owner, report)
}

#[test]
fn real_reef_label_metadata_reaches_the_native_metadata_catalog_adapter() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let mut fixture = catalog_fixture::Fixture::new();
    let oracle = std::fs::read_to_string(
        fixture::repository().join("testdata/fixtures/public-small/ceph/reef-label-prefix.hex"),
    )
    .unwrap();
    let mut block = hex::decode(oracle.lines().collect::<String>()).unwrap();
    assert_eq!(block.len(), 555);
    block.resize(ceph_wire::BDEV_LABEL_BLOCK_SIZE, 0);
    let label = ceph_wire::decode_bdev_label_block(&block).unwrap();
    assert_eq!(
        label.osd_uuid.to_string(),
        "12345678-1234-5678-90ab-cdef01234567"
    );
    let path = fixture.root.path().join("reef-label-metadata.raw");
    std::fs::write(&path, block).unwrap();
    let capture = fixture::freeze(&mut fixture, &path, StructureBootstrapSourceKind::RawFile);
    let (request, owner, report) =
        discover(&mut fixture, vec![capture.clone()], "reef-metadata-probe");
    let (key, observation) = report
        .native_results
        .iter()
        .find_map(|(key, result)| match result {
            NativeActivityResult::Observation(result) => Some((key, result)),
            _ => None,
        })
        .unwrap();
    let probe: ImageFilesystemProbe =
        serde_json::from_value(observation.probe["nativeProbe"].clone()).unwrap();
    assert!(probe.candidates.is_empty());
    assert!(probe.is_exclusively_bluestore_probe());
    let activity = report
        .activities
        .iter()
        .find(|activity| &activity.work_key == key)
        .unwrap();
    let receipt_id = activity.output_receipt.as_deref().unwrap();
    let checkpoint = StructureRunRepo::new(&fixture.connection)
        .get_checkpoint(&owner.key, &owner.attempt_id, key, receipt_id)
        .unwrap()
        .unwrap();
    let stored = persistence_source::analysis_results::read_analysis_result_with_scope(
        fixture.root.path(),
        &capture.source,
        receipt_id,
        persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical,
    )
    .unwrap();
    assert_eq!(stored.receipt.id, checkpoint.checkpoint_id);
    assert_eq!(stored.output, serde_json::to_value(observation).unwrap());
    let entries: Vec<CapabilityEntry> =
        serde_json::from_value(checkpoint.payload["capabilities"].clone()).unwrap();
    let candidate = entries
        .iter()
        .find(|entry| entry.native_roles.contains(BLUESTORE_CANDIDATE_ROLE))
        .unwrap();
    assert!(!candidate.native_roles.contains(FILESYSTEM_CANDIDATE_ROLE));
    let mut index = CapabilityIndex::new(32).unwrap();
    for entry in &entries {
        index.publish(entry.clone()).unwrap();
    }
    let admitted = BTreeMap::from([(
        canonical_identity("source-capture-v1", &capture).unwrap(),
        capture.clone(),
    )]);
    let mut config = import_core::pipeline::prepare_import_source_config_with_kind(
        path.to_str().unwrap(),
        domain::DataSourcePlatform::Linux,
        None,
        Some(domain::DataSourceKind::Raw),
    )
    .unwrap();
    config.existing_data_source_id = Some(domain::DataSourceId(capture.source.source_id.clone()));
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_catalog(
        &mut registry,
        vec![NativeCatalogInput {
            capture,
            import_config: config,
            job_id: fixture.job_id.clone(),
            max_import_workers: None,
        }],
        None,
        None,
    )
    .unwrap();
    let adapters = registry.matching(candidate);
    assert!(
        !adapters.is_empty(),
        "actual BlueStore metadata must reach the catalog operation"
    );
    assert!(adapters
        .iter()
        .any(|adapter| matches!(adapter.bind(&BindingContext {
        request: &request, changed: candidate, capabilities: &index, admitted_captures: &admitted,
        source_queries: None,
    }).unwrap(), BindingDecision::Bound(activities) if !activities.is_empty())));
    assert_eq!(fixture.state(&observation.capture), "frozen");
    let source_id = domain::DataSourceId(observation.capture.source.source_id.clone());
    assert!(
        persistence_sqlite::repositories::CatalogPublicationRepo::new(&fixture.connection,)
            .find(&source_id)
            .unwrap()
            .is_none()
    );
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &source_id,
    )
    .unwrap();
    let binding = persistence_source::repositories::read_physical_content_binding(
        &control,
        &observation.capture.source,
    )
    .unwrap();
    assert_eq!(binding.source, observation.capture.source);
    assert_eq!(
        binding.logical_size,
        ceph_wire::BDEV_LABEL_BLOCK_SIZE as u64
    );
    assert_eq!(
        persistence_source::repositories::FileRepo::new(&control)
            .count_by_data_source(&source_id)
            .unwrap(),
        0
    );
    assert!(
        persistence_source::repositories::SourceMetaRepo::new(&control)
            .read("native-catalog:publication-result:v1")
            .unwrap()
            .is_none()
    );
}

#[test]
fn complete_shared_lvm_catalog_snapshot_reuses_the_original_native_discovery() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let mut fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&mut fixture, "lvm-native/shared-ext4", "pv", 2);
    let inputs = captures
        .iter()
        .map(|capture| {
            FrozenCollectionSource::registered(
                &fixture.connection,
                fixture.root.path(),
                capture,
                &fixture.cancel,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let probed = inputs
        .iter()
        .cloned()
        .map(|input| {
            ImageCollectionPlan::probe_frozen(input, &fixture.cancel)
                .unwrap()
                .probed
        })
        .collect::<Vec<_>>();
    let plan = ImageCollectionPlan::from_probed(probed, &fixture.cancel).unwrap();
    assert!(!plan.logical_volume_candidates().is_empty());
    let candidates = plan.logical_volume_candidates().to_vec();
    let snapshot = plan.catalog_snapshot().unwrap();
    let encoded = serde_json::to_value(&snapshot).unwrap();
    let restored_snapshot: ImageCollectionCatalogSnapshot =
        serde_json::from_value(encoded).unwrap();
    drop(plan);
    let restored =
        ImageCollectionPlan::restore_catalog_snapshot(restored_snapshot, inputs, &fixture.cancel)
            .unwrap();
    assert_eq!(restored.logical_volume_candidates(), candidates);
    assert_eq!(restored.catalog_snapshot().unwrap(), snapshot);
}

#[test]
fn incomplete_shared_lvm_member_is_not_sent_through_local_catalog_expansion() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let mut fixture = catalog_fixture::Fixture::new();
    let path = fixture::image(&fixture, "lvm-native/shared-ext4/pv-0.raw.gz", "one-pv.raw");
    let capture = fixture::freeze(&mut fixture, &path, StructureBootstrapSourceKind::RawFile);
    let (_, _, report) = discover(&mut fixture, vec![capture], "incomplete-shared-pv");
    let observation = report
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Observation(result) => Some(result),
            _ => None,
        })
        .unwrap();
    assert_eq!(observation.probe["catalogCandidate"], false);
    assert!(observation.probe["lvmMembers"]
        .as_array()
        .is_some_and(|members| !members.is_empty()));
    assert!(report.target_results.is_empty());
}
