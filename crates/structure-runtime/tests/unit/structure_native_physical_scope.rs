use crate as structure_runtime;
#[path = "../support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "../support/native_catalog_runtime_execution.rs"]
mod catalog_execution;
#[path = "../support/native_catalog_runtime_input.rs"]
mod catalog_input;
#[path = "../support/native_catalog_runtime_state.rs"]
mod catalog_state;
#[path = "../support/native_catalog_runtime_fixture.rs"]
mod fixture;

use fixture as catalog_fixture;

use std::collections::BTreeMap;

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{canonical_identity, ActivitySubject};
use structure_runtime::structure_runtime::{
    frontier::{self, CapabilityIndex},
    native_catalog::{native_catalog_activity, register_native_catalog},
    native_discovery::{native_source_seed, register_native_discovery},
    source_scope_id, ActivityDefinition, ActivityOutput, BindingContext, BindingDecision,
    ExecutableRegistry,
};

fn probe(
    fixture: &fixture::Fixture,
    input: &structure_runtime::structure_runtime::native_catalog::NativeCatalogInput,
    request: &domain::structure::StructureRequest,
    owner: &domain::structure::RunOwner,
    registry: &ExecutableRegistry,
) -> (ActivityDefinition, ActivityOutput) {
    let seed = native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(request).unwrap(),
    )
    .unwrap();
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    capabilities.publish(seed.clone()).unwrap();
    let admitted = BTreeMap::from([(
        canonical_identity("source-capture-v1", &input.capture).unwrap(),
        input.capture.clone(),
    )]);
    let handler = registry
        .get("native-probe-physical", "probe-native-source")
        .unwrap();
    let BindingDecision::Bound(mut definitions) = handler
        .bind(&BindingContext {
            request,
            changed: &seed,
            capabilities: &capabilities,
            admitted_captures: &admitted,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("physical input must bind its native probe")
    };
    let definition = definitions.pop().unwrap();
    fixture.admit(owner, &definition);
    let output = fixture
        .execute(registry, request, owner, &definition)
        .unwrap();
    output.validate(&definition).unwrap();
    (definition, output)
}

#[test]
fn a_verified_physical_probe_remains_valid_after_its_real_catalog_publication() {
    let fixture = fixture::Fixture::new();
    let input = fixture.input("physical-lifecycle");
    let request = fixture.request(vec![input.capture.clone()]);
    let owner = fixture.running(&request, "physical-lifecycle");
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, vec![input.clone()], None, None).unwrap();
    let (definition, output) = probe(&fixture, &input, &request, &owner, &registry);
    let physical = evidence_access::structure_access::acquire_registered_scope(
        &fixture.connection,
        fixture.root.path(),
        &input.capture.source,
    )
    .unwrap();
    let fork = physical.fork().unwrap();
    assert_eq!(physical.fingerprint(), fork.fingerprint());
    assert!(
        source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession::acquire(
            fixture.root.path(),
            &input.capture.source,
            definition.subject.identity().unwrap(),
            definition.work.input_capability_versions.clone(),
            domain::structure::StructureAttemptRef {
                attempt_id: owner.attempt_id.clone(),
                owner: owner.owner_id.clone()
            },
            "native-probe-physical".into(),
            structure_runtime::structure_runtime::native_discovery::NATIVE_ADAPTER_VERSION.into(),
        )
        .is_err()
    );
    let candidate = output
        .capabilities
        .iter()
        .find(|entry| entry.native_roles.contains("native-filesystem-candidate"))
        .unwrap();
    let catalog = native_catalog_activity(
        &request,
        &input.capture,
        candidate,
        input.max_import_workers,
    )
    .unwrap();
    fixture.admit(&owner, &catalog);
    let published = fixture
        .execute(&registry, &request, &owner, &catalog)
        .unwrap();
    published.validate(&catalog).unwrap();
    assert_eq!(fixture.state(&input.capture), "ready");
    output.proof.validate().unwrap();
    physical.validate_full().unwrap();
    fork.validate_full().unwrap();
    let mut capabilities = output.capabilities.clone();
    capabilities[0]
        .native_roles
        .insert("unobserved-storage-role".into());
    let structure_runtime::structure_runtime::NativeActivityResult::Observation(result) =
        output.native.unwrap()
    else {
        panic!("physical probe must return observations")
    };
    assert!(result
        .validate_binding(
            &ActivitySubject::Source {
                capture: input.capture.clone()
            },
            &definition.work.input_capability_versions,
            &capabilities,
        )
        .is_err());
    let revisions = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
        &fixture.connection,
    );
    let (_, mut replacement) = revisions
        .current(&fixture.case_id.0, &input.capture.source.source_id)
        .unwrap();
    replacement.metadata_identity = Some("changed-physical-source-metadata".into());
    revisions
        .bind(
            &fixture.case_id.0,
            &input.capture.source.source_id,
            &replacement,
            true,
        )
        .unwrap();
    assert!(output.proof.validate().is_err());
    assert!(physical.validate_full().is_err());
    assert!(fork.validate_full().is_err());
}

#[test]
fn changing_the_backing_file_invalidates_the_probe_and_its_forked_physical_scope() {
    let fixture = fixture::Fixture::new();
    let input = fixture.input("physical-file-change");
    let request = fixture.request(vec![input.capture.clone()]);
    let owner = fixture.running(&request, "physical-file-change");
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let (_, output) = probe(&fixture, &input, &request, &owner, &registry);
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &fixture.connection,
        fixture.root.path(),
        &input.capture.source,
    )
    .unwrap();
    let worker = scope.fork().unwrap();
    let id = domain::DataSourceId(input.capture.source.source_id.clone());
    let path =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&fixture.connection)
            .source_path(&id)
            .unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(1024)
        .unwrap();
    assert!(scope.validate_full().is_err());
    assert!(worker.validate_full().is_err());
    assert!(output.proof.validate().is_err());
}
