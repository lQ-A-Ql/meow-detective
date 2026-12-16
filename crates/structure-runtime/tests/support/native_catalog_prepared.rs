use crate as structure_runtime;
use std::collections::BTreeSet;

use domain::structure::{ActivityState, CapabilityKind, TargetStatus};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::{
    native_catalog::register_native_catalog,
    native_discovery::{native_source_seed, register_native_discovery, NativeObservationKind},
    run, source_scope_id, ActivityDefinition, ExecutableRegistry, NativeActivityResult,
    RuntimeStart,
};

use super::fixture::Fixture;

#[test]
fn saved_native_probe_drives_catalog_namespace_and_restores_the_same_receipts() {
    let mut fixture = Fixture::new();
    let input = fixture.input("prepared-native-catalog");
    let request = fixture.request(vec![input.capture.clone()]);
    let owner = fixture.running(&request, "prepared-native-catalog");
    let scope = source_scope_id(&request).unwrap();
    let mut receipts = None;
    for _ in 0..2 {
        let mut registry = ExecutableRegistry::new(16).unwrap();
        register_native_discovery(&mut registry).unwrap();
        register_native_catalog(&mut registry, vec![input.clone()], None, None).unwrap();
        let seed = native_source_seed(&fixture.connection, &input.capture, &scope).unwrap();
        let report = run(
            RuntimeStart {
                connection: &mut fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                registry: &registry,
                owner: &owner,
                submission: &domain::structure::StructureSubmission::from_registered(&request)
                    .unwrap(),
                cancel: &fixture.cancel,
            },
            vec![seed],
            vec![],
        )
        .unwrap();
        assert!(report.unavailable_activities.is_empty());
        assert!(report
            .activities
            .iter()
            .all(|activity| activity.state == ActivityState::Succeeded));
        let (probe_key, observation) = report
            .native_results
            .iter()
            .find_map(|(key, result)| match result {
                NativeActivityResult::Observation(result)
                    if result.kind == NativeObservationKind::Probe =>
                {
                    Some((key, result))
                }
                _ => None,
            })
            .unwrap();
        let (catalog_key, catalog) = report
            .native_results
            .iter()
            .find_map(|(key, result)| match result {
                NativeActivityResult::Catalog(result) => Some((key, result)),
                _ => None,
            })
            .unwrap();
        assert_eq!(catalog.capture, input.capture);
        let repository = StructureRunRepo::new(&fixture.connection);
        let probe_receipt = report
            .activities
            .iter()
            .find(|activity| &activity.work_key == probe_key)
            .unwrap()
            .output_receipt
            .as_deref()
            .unwrap();
        let probe_checkpoint = repository
            .get_checkpoint(&owner.key, &owner.attempt_id, probe_key, probe_receipt)
            .unwrap()
            .unwrap();
        let candidates: Vec<structure_runtime::structure_runtime::frontier::CapabilityEntry> =
            serde_json::from_value(probe_checkpoint.payload["capabilities"].clone()).unwrap();
        let candidate = candidates
            .iter()
            .find(|entry| entry.capability.kind == CapabilityKind::AcquiredBytes)
            .unwrap();
        let activities = repository
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap();
        assert!(activities.next_cursor.is_none());
        let definition: ActivityDefinition = serde_json::from_value(
            activities
                .entries
                .iter()
                .find(|entry| &entry.registration.activity.work_key == catalog_key)
                .unwrap()
                .registration
                .definition
                .clone(),
        )
        .unwrap();
        assert_eq!(
            definition.parameters["input"]["capability"],
            serde_json::to_value(&candidate.capability).unwrap()
        );
        assert_eq!(definition.parameters["parents"], serde_json::json!([]));
        assert_eq!(
            definition.work.input_capability_versions,
            BTreeSet::from([candidate.capability.id.clone()])
        );
        let actual_probe: evidence_access::datasource_service::ImageFilesystemProbe =
            serde_json::from_value(observation.probe["nativeProbe"].clone()).unwrap();
        assert!(!actual_probe.candidates.is_empty());
        assert_eq!(report.target_results.len(), 1);
        assert_eq!(report.target_results[0].status, TargetStatus::Verified);
        assert!(report.target_results[0].coverage.is_complete().unwrap());
        let actual_receipts = report
            .activities
            .iter()
            .map(|activity| {
                (
                    activity.work_key.clone(),
                    activity.output_receipt.clone().unwrap(),
                )
            })
            .collect::<BTreeSet<_>>();
        if let Some(expected) = &receipts {
            assert_eq!(&actual_receipts, expected);
        } else {
            receipts = Some(actual_receipts);
        }
    }
}

#[test]
fn raw_catalog_admission_preserves_the_actual_typed_resource_failure() {
    use domain::structure::{ResourceKind, TargetFailure};
    use structure_runtime::structure_runtime::{
        native_catalog::native_catalog_activity, RuntimeError,
    };

    let mut fixture = Fixture::new();
    let input = fixture.input("resource-limited-native-catalog");
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.resource_policy.bytes = 1;
    request.resource_policy.page_bytes = 1;
    let seed = native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let activity =
        native_catalog_activity(&request, &input.capture, &seed, input.max_import_workers).unwrap();
    let registry = fixture.registry(vec![input.clone()]);
    let owner = fixture.running(&request, "resource-limited-native-catalog");
    fixture.admit(&owner, &activity);
    let error = fixture
        .execute(&registry, &request, &owner, &activity)
        .err()
        .expect("the native RAW parser cannot run within one byte");
    let RuntimeError::Target(TargetFailure::ResourceLimit {
        resource,
        required,
        limit,
    }) = error
    else {
        panic!("the native catalog resource failure must remain typed: {error:?}");
    };
    assert_eq!(resource, ResourceKind::Bytes);
    assert!(required > limit);
    assert_eq!(limit, 1);
    assert_ne!(fixture.state(&input.capture), "ready");
}
