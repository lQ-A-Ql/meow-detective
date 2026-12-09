use crate as structure_runtime;
#[path = "../support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "../support/native_catalog_runtime_execution.rs"]
mod catalog_execution;
#[path = "../support/native_catalog_runtime_input.rs"]
mod catalog_input;
#[path = "../support/native_catalog_runtime_registry.rs"]
mod catalog_registry;
#[path = "../support/native_catalog_runtime_fixture.rs"]
mod fixture;

use fixture as catalog_fixture;

use std::collections::{BTreeMap, BTreeSet};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{
    canonical_identity, RunOwner, SourceCaptureRef, StructureGoal, StructureRequest,
};
use structure_runtime::structure_runtime::{
    frontier::{self, CapabilityIndex},
    native_catalog::{
        native_catalog_activity, published_source_seed, register_published_catalog,
        NativeCatalogInput,
    },
    native_ceph::{catalog_ceph_seed, register_native_ceph, NATIVE_CEPH_PUBLISHED_ROLE},
    native_discovery::native_source_seed,
    source_scope_id, ActivityDefinition, ActivityOutput, ActivityProof, BindingContext,
    BindingDecision, ExecutableRegistry, NativeActivityResult, RuntimeError,
};

fn published(fixture: &fixture::Fixture, input: &NativeCatalogInput) -> ActivityOutput {
    let request = fixture.request(vec![input.capture.clone()]);
    let scope = source_scope_id(&request).unwrap();
    let entry = native_source_seed(&fixture.connection, &input.capture, &scope).unwrap();
    let activity =
        native_catalog_activity(&request, &input.capture, &entry, input.max_import_workers)
            .unwrap();
    let owner = fixture.running(&request, "ceph-source-publication");
    fixture.admit(&owner, &activity);
    fixture
        .execute(
            &fixture.registry(vec![input.clone()]),
            &request,
            &owner,
            &activity,
        )
        .unwrap()
}

fn published_query(
    fixture: &fixture::Fixture,
    capture: &SourceCaptureRef,
) -> (
    ExecutableRegistry,
    StructureRequest,
    RunOwner,
    ActivityDefinition,
) {
    let request = fixture.request(vec![capture.clone()]);
    let entry = published_source_seed(
        &fixture.connection,
        capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(4).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let admitted = BTreeMap::from([(
        canonical_identity("source-capture-v1", capture).unwrap(),
        capture.clone(),
    )]);
    let capabilities = CapabilityIndex::new(8).unwrap();
    let operations = registry.matching(&entry);
    assert_eq!(operations.len(), 1);
    let BindingDecision::Bound(mut activities) = operations[0]
        .bind(&BindingContext {
            request: &request,
            changed: &entry,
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
    let owner = fixture.running(&request, "ceph-published-query");
    fixture.admit(&owner, &activity);
    (registry, request, owner, activity)
}

#[test]
fn actual_filesystem_catalog_does_not_publish_bluestore_capabilities() {
    let fixture = fixture::Fixture::new();
    let input = fixture.input("filesystem");
    let output = published(&fixture, &input);
    let Some(NativeActivityResult::Catalog(result)) = &output.native else {
        panic!()
    };
    let ActivityProof::Snapshot(proof) = output.proof.as_ref() else {
        panic!()
    };
    let scope = source_scope_id(&fixture.request(vec![input.capture.clone()])).unwrap();
    assert!(catalog_ceph_seed(result, &scope, proof).unwrap().is_none());
    let (registry, request, owner, activity) = published_query(&fixture, &input.capture);
    let queried = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    queried.validate(&activity).unwrap();
    assert!(matches!(&queried.native,
        Some(NativeActivityResult::PublishedCatalog(result)) if result.capture == input.capture));
    assert_eq!(queried.capabilities.len(), 1);
    assert!(!queried.capabilities[0]
        .native_roles
        .contains(NATIVE_CEPH_PUBLISHED_ROLE));
}

#[test]
fn selected_source_inspection_does_not_open_an_unselected_missing_image() {
    let fixture = fixture::Fixture::new();
    let selected = fixture.input("selected");
    let unselected = fixture.input("unselected");
    let output = published(&fixture, &selected);
    std::fs::remove_file(&unselected.import_config.source_path).unwrap();
    let (registry, request, owner, activity) = published_query(&fixture, &selected.capture);
    let queried = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    queried.validate(&activity).unwrap();
    assert!(matches!(&queried.native,
        Some(NativeActivityResult::PublishedCatalog(result)) if result.capture == selected.capture));
    output.proof.validate().unwrap();
}

#[test]
fn published_source_seed_rejects_another_real_acquisition_identity() {
    let fixture = fixture::Fixture::new();
    let selected = fixture.input("selected");
    let unrelated = fixture.input("unrelated");
    published(&fixture, &selected);
    let (registry, request, owner, activity) = published_query(&fixture, &selected.capture);
    let mut capture = selected.capture.clone();
    capture.acquisition_id = unrelated.capture.acquisition_id;
    assert!(matches!(
        published_source_seed(
            &fixture.connection,
            &capture,
            &source_scope_id(&request).unwrap(),
        ),
        Err(RuntimeError::InvalidDefinition)
    ));
    let output = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    output.validate(&activity).unwrap();
    assert!(matches!(&output.native,
        Some(NativeActivityResult::PublishedCatalog(result)) if result.capture == selected.capture));
}

#[test]
fn ceph_binding_rejects_a_capture_outside_the_admitted_runtime_set() {
    let fixture = fixture::Fixture::new();
    let admitted = fixture.input("admitted");
    let excluded = fixture.input("excluded");
    let request = fixture.request(vec![admitted.capture.clone()]);
    let candidate = native_source_seed(
        &fixture.connection,
        &excluded.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    capabilities.publish(candidate.clone()).unwrap();
    let admitted_captures = BTreeMap::from([(
        canonical_identity("source-capture-v1", &admitted.capture).unwrap(),
        admitted.capture,
    )]);
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_ceph(&mut registry).unwrap();
    let operation = registry
        .get("native-ceph-source", "inspect-published-ceph-source")
        .unwrap();
    assert!(matches!(
        operation
            .bind(&BindingContext {
                request: &request,
                changed: &candidate,
                capabilities: &capabilities,
                admitted_captures: &admitted_captures,
                source_queries: None,
            })
            .unwrap(),
        BindingDecision::NotMatched
    ));
}

#[test]
fn range_read_goal_does_not_bind_ceph_import_work() {
    let fixture = fixture::Fixture::new();
    let input = fixture.input("range");
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    let candidate = native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    capabilities.publish(candidate.clone()).unwrap();
    let admitted_captures = BTreeMap::from([(
        canonical_identity("source-capture-v1", &input.capture).unwrap(),
        input.capture,
    )]);
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_ceph(&mut registry).unwrap();
    let operation = registry
        .get("native-ceph-source", "inspect-published-ceph-source")
        .unwrap();
    assert!(matches!(
        operation
            .bind(&BindingContext {
                request: &request,
                changed: &candidate,
                capabilities: &capabilities,
                admitted_captures: &admitted_captures,
                source_queries: None,
            })
            .unwrap(),
        BindingDecision::NotMatched
    ));
}
