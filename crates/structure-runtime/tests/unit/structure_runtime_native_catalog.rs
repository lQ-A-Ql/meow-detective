use crate as structure_runtime;
use crate::tests::capability_index_test_ext;
use persistence_sqlite::CaseReadAccess as _;
#[path = "../support/native_catalog_prepared.rs"]
mod catalog_prepared;
use super::catalog_fixture as fixture;
use crate::tests::discovery_fixture;
#[path = "../support/native_lineage_completion.rs"]
mod lineage_completion;
#[path = "../support/native_lineage_namespace.rs"]
mod lineage_namespace;
#[path = "../support/native_lineage_query.rs"]
mod lineage_query;

use std::{collections::BTreeSet, sync::atomic::Ordering};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{ActivityState, CapabilityKind, TargetCoverage, TargetStatus};
use structure_runtime::structure_runtime::{
    native_catalog::{
        native_catalog_activity, validate_capabilities, validate_result, NATIVE_CATALOG_SOURCE_ROLE,
    },
    registered_source_seed, run, source_scope_id, ActivityProof, NativeActivityResult,
    RuntimeError, RuntimeStart,
};

fn seed(
    fixture: &fixture::Fixture,
    request: &domain::structure::StructureRequest,
    capture: &domain::structure::SourceCaptureRef,
) -> structure_runtime::structure_runtime::frontier::CapabilityEntry {
    let scope = source_scope_id(request).unwrap();
    let mut entry = registered_source_seed(&fixture.connection, capture, &scope).unwrap();
    entry.native_roles = BTreeSet::from([NATIVE_CATALOG_SOURCE_ROLE.into()]);
    entry
}

#[test]
fn an_actual_empty_directory_retains_a_valid_namespace_eof() {
    use structure_runtime::structure_runtime::native_catalog::{
        published_source_seed, register_published_catalog,
    };

    let mut fixture = fixture::Fixture::new();
    let input = fixture.observed_directory_with_files("empty-directory", &[]);
    let request = fixture.request(vec![input.capture.clone()]);
    let owner = fixture.running(&request, "empty-directory");
    let mut registry = structure_runtime::structure_runtime::ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let seed = published_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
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
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let namespace = report
        .native_results
        .values()
        .find_map(|native| match native {
            NativeActivityResult::Namespace(result) => Some(result),
            _ => None,
        })
        .unwrap();
    assert!(namespace.checkpoint.eof);
    assert!(namespace
        .coverage
        .manifest
        .as_ref()
        .unwrap()
        .eof_witness_sha256
        .is_some());
    let mut pages = namespace
        .pages(fixture.root.path(), &fixture.cancel)
        .unwrap();
    while let Some(page) = pages.next_page().unwrap() {
        assert!(page
            .page
            .entries
            .iter()
            .all(|entry| entry.entry_type == domain::EntryType::Directory));
    }
    pages.finish().unwrap();
}

#[test]
fn real_raw_bootstrap_catalog_runs_on_worker_reader_and_namespace_reaches_eof() {
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("source");
    let request = fixture.request(vec![input.capture.clone()]);
    let entry = seed(&fixture, &request, &input.capture);
    let registry = fixture.registry(vec![input.clone()]);
    let owner = fixture.running(&request, "catalog-eof");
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
        vec![entry],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activities.len(), 2);
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert!(report.target_results[0].coverage.is_complete().unwrap());
    assert_eq!(fixture.state(&input.capture), "ready");
    let run_repo = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection);
    for (key, native) in &report.native_results {
        let receipt = report
            .activities
            .iter()
            .find(|activity| &activity.work_key == key)
            .unwrap()
            .output_receipt
            .as_deref()
            .unwrap();
        let checkpoint = run_repo
            .get_checkpoint(&owner.key, &owner.attempt_id, key, receipt)
            .unwrap()
            .unwrap();
        assert_eq!(checkpoint.checkpoint_id, receipt);
        match native {
            NativeActivityResult::Catalog(_) => {
                assert_eq!(checkpoint.payload["sourceComplete"], true)
            }
            NativeActivityResult::Namespace(_) => assert_eq!(
                checkpoint.payload.get("sourceComplete"),
                Some(&serde_json::Value::Null),
            ),
            _ => panic!("only catalog and namespace activities are registered"),
        }
    }
    let (namespace_key, result) = report
        .native_results
        .iter()
        .find_map(|(key, result)| match result {
            NativeActivityResult::Namespace(result) => Some((key, result)),
            _ => None,
        })
        .unwrap();
    assert!(result.checkpoint.eof);
    assert!(result.checkpoint.verified_objects > 1);
    assert!(result.coverage.manifest.as_ref().unwrap().page_count > 0);
    result
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .unwrap();
    let receipt = report
        .activities
        .iter()
        .find(|activity| &activity.work_key == namespace_key)
        .unwrap()
        .output_receipt
        .as_deref()
        .unwrap();
    let saved = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &input.capture.source,
        receipt,
    )
    .unwrap();
    let payload = serde_json::to_value(result).unwrap();
    assert_eq!(saved.output, payload);
    assert_eq!(
        saved.receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&payload).unwrap(),)
    );
    let mut paths = BTreeSet::new();
    let mut pages = result.pages(fixture.root.path(), &fixture.cancel).unwrap();
    while let Some(page) = pages.next_page().unwrap() {
        paths.extend(page.page.entries.into_iter().map(|entry| entry.path));
    }
    pages.finish().unwrap();
    assert!(paths
        .iter()
        .any(|path| path.ends_with("REPORT/DATA/VALUES.BIN")));
}

#[test]
fn catalog_publication_uses_the_same_real_job_for_two_independent_sources() {
    let mut fixture = fixture::Fixture::new();
    let first = fixture.input("first");
    let second = fixture.input("second");
    let request = fixture.request(vec![first.capture.clone(), second.capture.clone()]);
    let registry = fixture.registry(vec![first.clone(), second.clone()]);
    let owner = fixture.running(&request, "shared-job");
    let mut operations = BTreeSet::new();
    for input in [first, second] {
        let entry = seed(&fixture, &request, &input.capture);
        let activity =
            native_catalog_activity(&request, &input.capture, &entry, input.max_import_workers)
                .unwrap();
        fixture.admit(&owner, &activity);
        let output = fixture
            .execute(&registry, &request, &owner, &activity)
            .unwrap();
        output.validate(&activity).unwrap();
        let NativeActivityResult::Catalog(result) = output.native.unwrap() else {
            panic!()
        };
        assert_eq!(result.publication.attempt_id, fixture.job_id.0);
        assert_eq!(
            result.publication.operation_id,
            import_core::catalog::source_import_operation_id(
                &domain::DataSourceId(input.capture.source.source_id.clone()),
                &fixture.job_id,
            )
        );
        assert!(operations.insert(result.publication.operation_id));
    }
    assert_eq!(operations.len(), 2);
}

#[test]
fn catalog_import_worker_setting_is_bound_and_enforced_by_the_actual_builder() {
    let mut fixture = fixture::Fixture::new();
    let mut input = fixture.input("import-worker-setting");
    input.max_import_workers = Some(1);
    let request = fixture.request(vec![input.capture.clone()]);
    let entry = seed(&fixture, &request, &input.capture);
    let mut identities = BTreeSet::new();
    for limit in [None, Some(1), Some(2)] {
        let activity = native_catalog_activity(&request, &input.capture, &entry, limit).unwrap();
        assert_eq!(
            activity.parameters["maxImportWorkers"],
            serde_json::json!(limit)
        );
        assert!(identities.insert(activity.key().unwrap()));
    }
    assert!(matches!(
        native_catalog_activity(&request, &input.capture, &entry, Some(0)),
        Err(RuntimeError::InvalidDefinition)
    ));
    let mut invalid = input.clone();
    invalid.max_import_workers = Some(0);
    let mut invalid_registry =
        structure_runtime::structure_runtime::ExecutableRegistry::new(16).unwrap();
    assert!(matches!(
        structure_runtime::structure_runtime::native_catalog::register_native_catalog(
            &mut invalid_registry,
            vec![invalid],
            None,
            None,
        ),
        Err(RuntimeError::InvalidRegistration)
    ));
    let activity =
        native_catalog_activity(&request, &input.capture, &entry, input.max_import_workers)
            .unwrap();
    let registry = fixture.registry(vec![input.clone()]);
    let owner = fixture.running(&request, "import-worker-setting");
    fixture.admit(&owner, &activity);
    let output = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    output.validate(&activity).unwrap();
    let NativeActivityResult::Catalog(result) = output.native.as_ref().unwrap() else {
        panic!("actual RAW execution must publish the native catalog");
    };
    assert_eq!(result.capture, input.capture);
    assert_eq!(result.counts.failed, 0);
    let namespace = result.namespace.as_ref().unwrap();
    let mut snapshot = namespace.open(fixture.root.path()).unwrap();
    let page = snapshot.page(None).unwrap();
    assert!(!page.entries.is_empty());
    let persisted = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection)
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest::default(),
        )
        .unwrap();
    assert_eq!(
        persisted.entries[0].registration.definition["parameters"]["maxImportWorkers"],
        1
    );
    let mut changed = activity.clone();
    changed.parameters["maxImportWorkers"] = serde_json::json!(2);
    assert!(matches!(
        fixture.execute(&registry, &request, &owner, &changed),
        Err(RuntimeError::InvalidDefinition)
    ));
}

#[test]
fn published_catalog_reuses_manifest_and_receipt_without_rebuilding_a_generation() {
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("published");
    let request = fixture.request(vec![input.capture.clone()]);
    let entry = seed(&fixture, &request, &input.capture);
    let activity =
        native_catalog_activity(&request, &input.capture, &entry, input.max_import_workers)
            .unwrap();
    let registry = fixture.registry(vec![input.clone()]);
    let owner = fixture.running(&request, "reuse");
    fixture.admit(&owner, &activity);
    let first = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    let NativeActivityResult::Catalog(first_result) = first.native.as_ref().unwrap() else {
        panic!()
    };
    let path = fixture
        .root
        .path()
        .join("sources")
        .join(&input.capture.source.source_id)
        .join("source.fjall")
        .join("source-generation.manifest.json");
    let bytes = std::fs::read(&path).unwrap();
    let second = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    let NativeActivityResult::Catalog(second_result) = second.native.as_ref().unwrap() else {
        panic!()
    };
    assert_eq!(first_result, second_result);
    assert_eq!(bytes, std::fs::read(path).unwrap());
    second.validate(&activity).unwrap();
}

#[test]
fn catalog_proof_witness_and_published_locator_reject_changed_payloads() {
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("proof");
    let request = fixture.request(vec![input.capture.clone()]);
    let activity = native_catalog_activity(
        &request,
        &input.capture,
        &seed(&fixture, &request, &input.capture),
        input.max_import_workers,
    )
    .unwrap();
    let registry = fixture.registry(vec![input]);
    let owner = fixture.running(&request, "proof");
    fixture.admit(&owner, &activity);
    let output = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    let NativeActivityResult::Catalog(result) = output.native.as_ref().unwrap() else {
        panic!()
    };
    let ActivityProof::Snapshot(proof) = output.proof.as_ref() else {
        panic!()
    };
    let payload = serde_json::to_value(result).unwrap();
    assert_eq!(
        proof.receipt().output_sha256,
        infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&payload).unwrap(),)
    );
    let reference = persistence_source::analysis_results::write_analysis_result(
        fixture.root.path(),
        proof.receipt(),
        &payload,
    )
    .unwrap();
    let saved = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &result.capture.source,
        &reference.receipt_id,
    )
    .unwrap();
    assert_eq!(saved.reference, reference);
    assert_eq!(saved.receipt, *proof.receipt());
    assert_eq!(saved.output, payload);
    validate_capabilities(
        result,
        &output.capabilities[0].scope_id,
        &output.capabilities,
        proof,
    )
    .unwrap();
    assert!(output.capabilities[0]
        .native_roles
        .contains("native-platform-linux"));
    let mut changed = result.clone();
    changed.namespace.as_mut().unwrap().snapshot_id.push('x');
    assert!(validate_result(
        &changed,
        &fixture.connection,
        fixture.root.path(),
        &fixture.cancel
    )
    .is_err());
    let mut capabilities = output.capabilities.clone();
    capabilities[0]
        .native_roles
        .insert("native-platform-windows".into());
    assert!(matches!(
        validate_capabilities(result, &capabilities[0].scope_id, &capabilities, proof),
        Err(RuntimeError::InvalidOutput)
    ));
}

#[test]
fn published_catalog_snapshot_scope_reports_busy_and_reuses_generation_after_release() {
    use domain::structure::StructureAttemptRef;
    use source_kernel::resources::ResourceError;
    use source_kernel::resources::Resources;
    use std::collections::BTreeMap;
    use structure_runtime::structure_runtime::{
        run_resources::RunResources, target_control::ActivityConsumers, ExecutionContext,
    };
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("published-admission");
    let initial_request = fixture.request(vec![input.capture.clone()]);
    let entry = seed(&fixture, &initial_request, &input.capture);
    let initial = native_catalog_activity(
        &initial_request,
        &input.capture,
        &entry,
        input.max_import_workers,
    )
    .unwrap();
    let registry = fixture.registry(vec![input.clone()]);
    let initial_owner = fixture.running(&initial_request, "publish-before-admission");
    fixture.admit(&initial_owner, &initial);
    let first = fixture
        .execute(&registry, &initial_request, &initial_owner, &initial)
        .unwrap();
    let Some(NativeActivityResult::Catalog(expected)) = first.native.as_ref() else {
        panic!("native catalog result required")
    };
    let expected = expected.clone();
    drop(first);
    let mut request = initial_request;
    request.resource_policy.bytes = 16 * 1024 * 1024;
    let activity =
        native_catalog_activity(&request, &input.capture, &entry, input.max_import_workers)
            .unwrap();
    let owner = fixture.running(&request, "snapshot-admission");
    fixture.admit(&owner, &activity);
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _scope = resources.enter();
    let published = import_core::catalog::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &input.capture,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(expected, published);
    let occupied = resources
        .pool()
        .try_acquire(
            Resources {
                bytes: request.resource_policy.bytes - 32 * 1024,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let error = source_kernel::source_runtime::SnapshotAnalysisSession::acquire(
        fixture.root.path(),
        &input.capture.source,
        activity.subject.identity().unwrap(),
        activity.work.input_capability_versions.clone(),
        StructureAttemptRef {
            attempt_id: owner.attempt_id.clone(),
            owner: owner.owner_id.clone(),
        },
        activity.work.adapter_id.clone(),
        activity.work.policy_version.clone(),
    )
    .err()
    .expect("snapshot scope must require the occupied memory");
    assert!(matches!(
        ResourceError::find(&error),
        Some(ResourceError::Busy)
    ));
    assert_eq!(fixture.state(&input.capture), "ready");
    drop(occupied);
    let batch = source_kernel::source_runtime::VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    }))
    .unwrap();
    let consumers = ActivityConsumers::direct(&activity).unwrap();
    let proofs = BTreeMap::new();
    let context = ExecutionContext {
        connection: fixture.connection.read(),
        case_root: fixture.root.path(),
        request: &request,
        owner: &owner,
        batch: &batch,
        input_proofs: &proofs,
        cancel: &fixture.cancel,
        resources: &resources,
        consumers: &consumers,
    };
    let operation = registry
        .get(&activity.work.adapter_id, &activity.work.operation_id)
        .unwrap();
    let output = operation.execute(&activity, &context).unwrap();
    output.validate(&activity).unwrap();
    let Some(NativeActivityResult::Catalog(actual)) = output.native.as_ref() else {
        panic!("native catalog result required")
    };
    assert_eq!(actual, &expected);
    assert!(matches!(output.proof.as_ref(), ActivityProof::Snapshot(_)));
}

#[test]
fn catalogue_registration_covers_observed_bytes_blocks_and_namespaces() {
    use structure_runtime::structure_runtime::native_discovery::BLUESTORE_CANDIDATE_ROLE;

    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("descriptors");
    let registry = fixture.registry(vec![input]);
    let kinds = registry
        .descriptors()
        .into_iter()
        .filter(|descriptor| descriptor.adapter_id == "native-catalog")
        .map(|descriptor| descriptor.input_kind)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        kinds,
        BTreeSet::from([
            CapabilityKind::AcquiredBytes,
            CapabilityKind::BlockRange,
            CapabilityKind::Namespace,
        ])
    );
    assert!(registry
        .descriptors()
        .iter()
        .any(|descriptor| descriptor.adapter_id == "native-namespace"));
    let metadata = registry
        .descriptors()
        .into_iter()
        .filter(|descriptor| descriptor.input_role == BLUESTORE_CANDIDATE_ROLE)
        .map(|descriptor| (descriptor.operation_id, descriptor.input_kind))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        metadata,
        BTreeSet::from([
            (
                "build-bluestore-catalog".into(),
                CapabilityKind::AcquiredBytes
            ),
            (
                "build-block-bluestore-catalog".into(),
                CapabilityKind::BlockRange
            ),
        ])
    );
}

#[test]
fn pre_cancelled_catalog_and_lost_activity_owner_cannot_publish() {
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("cancelled");
    let request = fixture.request(vec![input.capture.clone()]);
    let activity = native_catalog_activity(
        &request,
        &input.capture,
        &seed(&fixture, &request, &input.capture),
        input.max_import_workers,
    )
    .unwrap();
    let registry = fixture.registry(vec![input.clone()]);
    let owner = fixture.running(&request, "cancel");
    assert!(matches!(
        fixture.execute(&registry, &request, &owner, &activity),
        Err(RuntimeError::LostOwner)
    ));
    fixture.admit(&owner, &activity);
    fixture.cancel.store(true, Ordering::Release);
    assert!(matches!(
        fixture.execute(&registry, &request, &owner, &activity),
        Err(RuntimeError::Target(
            domain::structure::TargetFailure::Cancelled { .. }
        ))
    ));
    assert_ne!(fixture.state(&input.capture), "ready");
}

#[test]
fn catalog_input_capability_must_reference_the_actual_source_view() {
    let mut fixture = fixture::Fixture::new();
    let first = fixture.input("first");
    let second = fixture.input("second");
    let request = fixture.request(vec![first.capture.clone(), second.capture.clone()]);
    let foreign = seed(&fixture, &request, &second.capture);
    assert!(matches!(
        native_catalog_activity(&request, &first.capture, &foreign, first.max_import_workers),
        Err(RuntimeError::InvalidDefinition)
    ));
    let coverage = foreign.capability.coverage;
    assert!(matches!(coverage, TargetCoverage::Bytes(_)));
}

#[test]
fn observed_directory_namespace_seed_reuses_the_published_native_catalog() {
    let mut fixture = fixture::Fixture::new();
    let input = fixture.observed_directory("logical");
    let request = fixture.request(vec![input.capture.clone()]);
    let entry = structure_runtime::structure_runtime::native_discovery::native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    assert_eq!(entry.capability.kind, CapabilityKind::Namespace);
    assert!(entry.native_roles.contains(NATIVE_CATALOG_SOURCE_ROLE));
    let owner = fixture.running(&request, "observed");
    let registry = fixture.registry(vec![input]);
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
        vec![entry],
        vec![],
    )
    .unwrap();
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert!(report
        .native_results
        .values()
        .any(|result| matches!(result, NativeActivityResult::Namespace(_))));
}

#[test]
fn a_pure_block_target_skips_the_catalog_adapter() {
    use structure_runtime::structure_runtime::{
        frontier::CapabilityIndex, BindingContext, BindingDecision,
    };
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("block-only");
    let mut request = fixture.request(vec![input.capture.clone()]);
    let entry = seed(&fixture, &request, &input.capture);
    let TargetCoverage::Bytes(coverage) = &entry.capability.coverage else {
        panic!()
    };
    request
        .targets
        .push(domain::structure::TargetSelector::Block {
            view_id: entry.capability.view_id.clone(),
            range: coverage.requested[0],
        });
    let registry = fixture.registry(vec![input.clone()]);
    let capabilities = CapabilityIndex::new(32).unwrap();
    let admitted_captures = std::collections::BTreeMap::from([(
        domain::structure::canonical_identity("source-capture-v1", &input.capture).unwrap(),
        input.capture,
    )]);
    for operation in registry.matching(&entry) {
        assert!(matches!(
            operation
                .bind(&BindingContext {
                    request: &request,
                    changed: &entry,
                    capabilities: &capabilities,
                    admitted_captures: &admitted_captures,
                    source_queries: None,
                })
                .unwrap(),
            BindingDecision::NotMatched
        ));
    }
}

#[test]
fn repeated_runs_reuse_catalog_and_keep_namespace_checkpoint_owners_independent() {
    let mut fixture = fixture::Fixture::new();
    let input = fixture.input("two-runs");
    let request = fixture.request(vec![input.capture.clone()]);
    let registry = fixture.registry(vec![input.clone()]);
    let mut checkpoints = BTreeSet::new();
    let mut publications = BTreeSet::new();
    for name in ["first-run", "second-run"] {
        let owner = fixture.running(&request, name);
        let entry = seed(&fixture, &request, &input.capture);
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
            vec![entry],
            vec![],
        )
        .unwrap();
        assert_eq!(report.target_results.len(), 1);
        assert_eq!(report.target_results[0].status, TargetStatus::Verified);
        for result in report.native_results.values() {
            match result {
                NativeActivityResult::Catalog(result) => {
                    publications.insert(result.publication.operation_id.clone());
                }
                NativeActivityResult::Namespace(result) => {
                    assert_eq!(result.checkpoint.run_id, owner.activity_run_id().unwrap());
                    assert!(checkpoints.insert(result.checkpoint.run_id.clone()));
                }
                _ => panic!("only catalog and namespace activities are registered"),
            }
        }
    }
    assert_eq!(publications.len(), 1);
    assert_eq!(checkpoints.len(), 2);
}

#[test]
fn unsupported_file_stream_and_range_selectors_do_not_bind_namespace_activities() {
    use structure_runtime::structure_runtime::{
        frontier::CapabilityIndex, BindingContext, BindingDecision,
    };
    let mut fixture = fixture::Fixture::new();
    let input = fixture.observed_directory("unsupported-file-selection");
    let (entry, _, file) = fixture.namespace_targets(&input);
    let mut stream = file.clone();
    let domain::structure::TargetSelector::File {
        stream: selected, ..
    } = &mut stream
    else {
        panic!()
    };
    *selected = Some("alternate".into());
    let mut range = file;
    let domain::structure::TargetSelector::File {
        range: selected, ..
    } = &mut range
    else {
        panic!()
    };
    *selected = Some(domain::structure::ByteRange::new(0, 1).unwrap());
    let registry = fixture.registry(vec![input.clone()]);
    let operation = registry
        .get("native-namespace", "traverse-native-namespace")
        .unwrap();
    let capabilities = CapabilityIndex::new(32).unwrap();
    let admitted_captures = std::collections::BTreeMap::from([(
        domain::structure::canonical_identity("source-capture-v1", &input.capture).unwrap(),
        input.capture.clone(),
    )]);
    for targets in [
        vec![stream.clone()],
        vec![range.clone()],
        vec![stream, range],
    ] {
        let mut request = fixture.request(vec![input.capture.clone()]);
        request.targets = targets;
        request.validate().unwrap();
        let page = operation
            .bind_page(
                &BindingContext {
                    request: &request,
                    changed: &entry,
                    capabilities: &capabilities,
                    admitted_captures: &admitted_captures,
                    source_queries: None,
                },
                0,
                1,
            )
            .unwrap();
        let BindingDecision::Bound(activities) = page.decision else {
            panic!("namespace binding must return a completed page");
        };
        assert!(activities.is_empty());
        assert!(page.next_position.is_none());
    }
}

#[test]
fn unsupported_file_selectors_preserve_supported_targets_in_the_same_binding_batch() {
    use structure_runtime::structure_runtime::{
        frontier::CapabilityIndex, BindingContext, BindingDecision,
    };
    let mut fixture = fixture::Fixture::new();
    let input = fixture.observed_directory("mixed-file-selection");
    let (entry, namespace, file) = fixture.namespace_targets(&input);
    let mut stream = file.clone();
    let domain::structure::TargetSelector::File {
        stream: selected, ..
    } = &mut stream
    else {
        panic!()
    };
    *selected = Some("alternate".into());
    let mut range = file.clone();
    let domain::structure::TargetSelector::File {
        range: selected, ..
    } = &mut range
    else {
        panic!()
    };
    *selected = Some(domain::structure::ByteRange::new(0, 1).unwrap());
    let unsupported_ids = [stream.identity().unwrap(), range.identity().unwrap()];
    let mut unavailable_namespace = namespace.clone();
    let domain::structure::TargetSelector::Namespace {
        namespace_snapshot, ..
    } = &mut unavailable_namespace
    else {
        panic!()
    };
    namespace_snapshot.push_str("-unavailable-version");
    let unavailable_namespace_id = unavailable_namespace.identity().unwrap();
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.targets = vec![
        stream,
        namespace.clone(),
        range,
        file.clone(),
        unavailable_namespace.clone(),
    ];
    request.validate().unwrap();
    let registry = fixture.registry(vec![input.clone()]);
    let operation = registry
        .get("native-namespace", "traverse-native-namespace")
        .unwrap();
    let capabilities = CapabilityIndex::new(32).unwrap();
    let admitted_captures = std::collections::BTreeMap::from([(
        domain::structure::canonical_identity("source-capture-v1", &input.capture).unwrap(),
        input.capture.clone(),
    )]);
    let BindingDecision::Bound(activities) = operation
        .bind(&BindingContext {
            request: &request,
            changed: &entry,
            capabilities: &capabilities,
            admitted_captures: &admitted_captures,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("supported namespace and full-file targets must remain bound")
    };
    assert_eq!(activities.len(), 2);
    assert_eq!(
        activities
            .iter()
            .map(|activity| activity.subject.identity().unwrap())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([namespace.identity().unwrap(), file.identity().unwrap(),])
    );
    assert!(activities.iter().all(|activity| !activity
        .requested_coverage
        .as_ref()
        .unwrap()
        .has_proven_portion()
        .unwrap()));
    let owner = fixture.running(&request, "mixed-namespace-targets");
    let source_seed = structure_runtime::structure_runtime::native_discovery::native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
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
        vec![source_seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.target_results.len(), request.targets.len());
    for result in &report.target_results {
        result.validate().unwrap();
    }
    let namespace_id = namespace.identity().unwrap();
    let completed_namespace = report
        .target_results
        .iter()
        .find(|result| result.target_id == namespace_id)
        .unwrap();
    assert_eq!(completed_namespace.status, TargetStatus::Verified);
    assert!(completed_namespace.coverage.is_complete().unwrap());
    let missing_version = report
        .target_results
        .iter()
        .find(|result| result.target_id == unavailable_namespace_id)
        .unwrap();
    assert_eq!(missing_version.status, TargetStatus::NeedsEvidence);
    assert_eq!(
        missing_version.required_capabilities,
        BTreeSet::from([CapabilityKind::Namespace])
    );
    assert_eq!(
        missing_version.error,
        Some(domain::structure::TargetFailure::MissingEvidence {
            requirement: domain::structure::EvidenceRequirement::NativeVersionWitness,
        })
    );
    assert!(missing_version.evidence_ids.is_empty());
    assert!(!missing_version.coverage.has_proven_portion().unwrap());
    assert!(matches!(&missing_version.coverage,
        TargetCoverage::Unresolved(selector) if selector == &unavailable_namespace));
    for id in unsupported_ids {
        let result = report
            .target_results
            .iter()
            .find(|result| result.target_id == id)
            .unwrap();
        assert_eq!(result.status, TargetStatus::NeedsEvidence);
        assert!(result.evidence_ids.is_empty());
        assert!(
            matches!(&result.error, Some(domain::structure::TargetFailure::MissingCapabilities {
            capabilities,
        }) if *capabilities == BTreeSet::from([CapabilityKind::FileRange]))
        );
        assert!(
            matches!(&result.coverage, TargetCoverage::Unresolved(selector)
            if selector.identity().unwrap() == id)
        );
    }
}

fn assert_published_derived_namespace(
    profile: &str,
    prefix: &str,
    expected: &str,
) -> (
    fixture::Fixture,
    Vec<domain::structure::SourceCaptureRef>,
    structure_runtime::structure_runtime::RuntimeReport,
) {
    use structure_runtime::structure_runtime::{
        native_catalog::register_native_catalog,
        native_discovery::{native_source_seed, register_native_discovery, NativeStoragePlan},
        ExecutableRegistry,
    };
    let mut fixture = fixture::Fixture::new();
    let parents = discovery_fixture::images(&mut fixture, profile, prefix, 2);
    let mut request = fixture.request(parents.clone());
    request.resource_policy.active_work_items = 256;
    let owner = fixture.running(&request, "materialize-native-catalog");
    let mut registry = ExecutableRegistry::new(32).unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, vec![], None, None).unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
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
    let derived = report
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Derived(result)
                if matches!(
                    (&result.plan.plan, expected),
                    (NativeStoragePlan::Md(_), "md")
                        | (NativeStoragePlan::Lvm(_), "lvm")
                        | (NativeStoragePlan::Btrfs(_), "btrfs")
                ) =>
            {
                Some(result)
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            let activities = persistence_sqlite::repositories::StructureRunRepo::new(
                &fixture.connection,
            )
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                persistence_sqlite::repositories::RunPageRequest::default(),
            )
            .map(|page| {
                page.entries
                    .into_iter()
                    .map(|entry| {
                        (
                            entry.registration.definition["work"]["adapterId"].clone(),
                            entry.registration.definition["work"]["operationId"].clone(),
                            entry.registration.activity.state,
                            entry.registration.activity.failure,
                        )
                    })
                    .collect::<Vec<_>>()
            });
            panic!(
                "expected native {expected} publication; activities={activities:?}; unavailable={:?}",
                report.unavailable_activities,
            );
        });
    let capture = derived.capture.clone();
    let storage = persistence_sqlite::repositories::DataSourceRepo::new(&fixture.connection)
        .find_storage(&domain::DataSourceId(capture.source.source_id.clone()))
        .unwrap()
        .unwrap();
    let platform = domain::DataSourcePlatform::from_storage_str(Some(&storage.platform)).unwrap();
    let payload = serde_json::to_value(derived).unwrap();
    assert_eq!(
        payload["platform"].as_str(),
        Some(platform.as_storage_str())
    );
    let decoded: structure_runtime::structure_runtime::native_discovery::DerivedPublicationResult =
        serde_json::from_value(payload).unwrap();
    assert_eq!(decoded, *derived);
    decoded
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .unwrap();
    assert!(report.native_results.values().any(|native| matches!(native,
        NativeActivityResult::Namespace(result) if result.capture == capture && result.checkpoint.eof)));
    if expected != "btrfs" {
        assert!(report.native_results.values().any(|native| matches!(native,
            NativeActivityResult::PublishedCatalog(result) if result.capture == capture)));
    }
    let generation = fixture
        .root
        .path()
        .join("sources")
        .join(&capture.source.source_id)
        .join("source.fjall");
    let manifest = generation.join("source-generation.manifest.json");
    let seal = generation.join("source-generation.seal");
    let manifest_bytes = std::fs::read(&manifest).unwrap();
    let seal_bytes = std::fs::read(&seal).unwrap();
    drop(report);
    let mut request = fixture.request(vec![capture.clone()]);
    request.resource_policy.active_work_items = 256;
    let owner = fixture.running(&request, "query-published-catalog");
    let mut registry = ExecutableRegistry::new(32).unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, vec![], None, None).unwrap();
    let seed = native_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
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
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report.native_results.values().any(|native| matches!(native,
        NativeActivityResult::PublishedCatalog(result) if result.capture == capture)));
    assert!(!report
        .native_results
        .values()
        .any(|native| matches!(native, NativeActivityResult::Catalog(_))));
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert!(report.target_results[0].coverage.is_complete().unwrap());
    for native in report.native_results.values() {
        if let NativeActivityResult::PublishedCatalog(result) = native {
            result
                .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
                .unwrap();
        }
    }
    assert_eq!(manifest_bytes, std::fs::read(manifest).unwrap());
    assert_eq!(seal_bytes, std::fs::read(seal).unwrap());
    (fixture, parents, report)
}

#[test]
fn published_md_catalog_outside_initial_import_inputs_reaches_namespace_eof() {
    assert_published_derived_namespace("mdraid/raid0-ext4", "member", "md");
}

#[test]
fn published_lvm_catalog_outside_initial_import_inputs_reaches_namespace_eof() {
    assert_published_derived_namespace("lvm-native/shared-ext4", "pv", "lvm");
}

#[test]
fn published_btrfs_catalog_outside_initial_import_inputs_reaches_namespace_eof() {
    assert_published_derived_namespace("btrfs-pool/raid1", "member", "btrfs");
}

#[test]
fn published_derived_namespaces_automatically_retain_all_original_members_and_receipts() {
    for (profile, prefix, expected) in [
        ("mdraid/raid0-ext4", "member", "md"),
        ("lvm-native/shared-ext4", "pv", "lvm"),
        ("btrfs-pool/raid1", "member", "btrfs"),
    ] {
        let (fixture, parents, report) =
            assert_published_derived_namespace(profile, prefix, expected);
        let mut namespaces = 0;
        for (key, native) in &report.native_results {
            if let NativeActivityResult::Namespace(result) = native {
                let receipt_id = report
                    .activities
                    .iter()
                    .find(|activity| &activity.work_key == key)
                    .unwrap()
                    .output_receipt
                    .as_deref()
                    .unwrap();
                let stored = persistence_source::analysis_results::read_analysis_result(
                    fixture.root.path(),
                    &result.capture.source,
                    receipt_id,
                )
                .unwrap();
                lineage_namespace::assert_file_sources(
                    &fixture.connection,
                    fixture.root.path(),
                    result,
                    &stored.receipt,
                    &parents,
                    &fixture.cancel,
                );
                namespaces += 1;
            }
        }
        assert!(namespaces > 0);
    }
}

#[test]
fn actual_linux_artifact_runtime_records_retain_automatic_file_and_receipt_lineage() {
    use domain::evidence_lineage::{EvidenceRef, ReceiptRef};
    use import_core::processing::ImportAnalysisMode;
    use persistence_source::{runtime::open_source_read_only, store::ScanDirection};
    use structure_runtime::structure_runtime::{
        native_catalog::{published_source_seed, register_published_catalog},
        native_processing::{register_selected_native_processing, NativeProcessingSelection},
        ExecutableRegistry,
    };

    let mut fixture = fixture::Fixture::new();
    let input = fixture.observed_directory_with_files(
        "artifact-lineage",
        &[("home/analyst/.bash_history", b"whoami\nls -la /var/log\n")],
    );
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.resource_policy.page_rows = 1;
    request
        .goals
        .insert(domain::structure::StructureGoal::Analyze);
    request.analysis_profiles.insert("native-artifacts".into());
    let owner = fixture.running(&request, "artifact-lineage");
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::Artifacts,
        Default::default(),
        None,
    )
    .unwrap();
    let seed = published_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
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
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let (analysis_key, analysis) = report
        .analysis_results
        .iter()
        .find(|(_, result)| result.details["kind"] == "artifacts")
        .expect("the actual Linux artifact parser must execute in the unified Runtime");
    assert_eq!(analysis.processing_complete().unwrap(), Some(true));
    let generation = ReceiptRef::from_snapshot(&analysis.receipt)
        .unwrap()
        .generation()
        .clone();
    let (namespace_key, namespace) = report
        .native_results
        .iter()
        .find_map(|(key, result)| match result {
            NativeActivityResult::Namespace(namespace)
                if namespace.capture == input.capture && namespace.checkpoint.eof =>
            {
                Some((key, namespace))
            }
            _ => None,
        })
        .unwrap();
    let namespace_receipt_id = report
        .activities
        .iter()
        .find(|activity| &activity.work_key == namespace_key)
        .unwrap()
        .output_receipt
        .as_deref()
        .unwrap();
    let namespace_receipt = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &input.capture.source,
        namespace_receipt_id,
    )
    .unwrap()
    .receipt;
    let file_generation = ReceiptRef::from_snapshot(&namespace_receipt)
        .unwrap()
        .generation()
        .clone();
    assert_eq!(file_generation, generation);
    let native =
        open_source_read_only(fixture.root.path(), &input.capture.source.source_id).unwrap();
    let snapshot = native.snapshot();
    let mut cursor = None;
    let mut records = 0;
    let mut command = false;
    loop {
        let page = native
            .artifact_list_by_source(
                &snapshot,
                &input.capture.source.source_id,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )
            .unwrap();
        for record in page.records {
            assert!(record.source_object_id.is_some());
            command |= serde_json::to_string(&record.attrs)
                .unwrap()
                .contains("whoami");
            let artifact =
                EvidenceRef::artifact(generation.clone(), domain::ArtifactId(record.id.clone()))
                    .unwrap();
            let file = EvidenceRef::file(
                file_generation.clone(),
                domain::FileEntryId(record.source_object_id.clone().unwrap()),
            )
            .unwrap();
            lineage_query::assert_artifact_file(&fixture.connection, &artifact, &file);
            lineage_query::assert_automatic_sources(
                &fixture.connection,
                &artifact,
                std::slice::from_ref(&input.capture),
                &analysis.receipt.id,
            );
            lineage_query::assert_automatic_sources(
                &fixture.connection,
                &file,
                std::slice::from_ref(&input.capture),
                &namespace_receipt.id,
            );
            records += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert!(
        command,
        "actual bash history must retain the whoami command"
    );
    assert!(records > 0);
    assert_eq!(
        analysis.details["counts"]["artifactRecords"].as_u64(),
        Some(records)
    );
    let analysis_projection = lineage_completion::assert_completed_projection(
        &fixture.connection,
        &owner,
        analysis_key,
        &analysis.receipt.id,
        records + 1,
    );
    assert_eq!(analysis_projection.page_rows, 1);
    let repo = persistence_sqlite::repositories::EvidenceLineageRepo::new(&fixture.connection);
    let registrations = repo.archives(&owner.key.case_id, i64::MAX as u64).unwrap();
    let archive = registrations
        .iter()
        .find(|entry| entry.seal.kind == "native-processing")
        .unwrap();
    assert_eq!(archive.seal.count, records);
    assert!(registrations
        .iter()
        .any(|entry| entry.seal.kind == "namespace"));
    let proof =
        persistence_source::lineage_archive_inclusion_proof(fixture.root.path(), archive, 1)
            .unwrap();
    assert_eq!(
        proof.record.execution.verification().receipt().id(),
        analysis.receipt.id
    );
    let mut changed = proof;
    changed.record.position += 1;
    assert!(changed.verify(&archive.seal).is_err());
    assert!(
        persistence_sqlite::repositories::LedgerRepo::new(&fixture.connection)
            .verify(Some(&owner.key.case_id))
            .unwrap()
            .valid
    );
    let namespace_projection = lineage_completion::assert_completed_projection(
        &fixture.connection,
        &owner,
        namespace_key,
        &namespace_receipt.id,
        namespace.checkpoint.verified_objects + 1,
    );
    assert_eq!(namespace_projection.page_rows, 1);
}

#[test]
fn namespace_over_the_previous_total_page_boundary_keeps_every_record_and_real_eof() {
    use structure_runtime::structure_runtime::{
        native_catalog::{published_source_seed, register_published_catalog},
        ExecutableRegistry,
    };

    let mut fixture = fixture::Fixture::new();
    let names = (0..4097)
        .map(|index| format!("evidence-{index:04}.txt"))
        .collect::<Vec<_>>();
    let bytes = b"complete namespace evidence";
    let files = names
        .iter()
        .map(|name| (name.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    let input = fixture.observed_directory_with_files("paged-namespace", &files);
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.resource_policy.page_rows = 64;
    let owner = fixture.running_without_job(&request, "namespace-over-page-boundary");
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let seed = published_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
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
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let (namespace_key, result) = report
        .native_results
        .iter()
        .find_map(|(key, native)| match native {
            NativeActivityResult::Namespace(result) => Some((key, result)),
            _ => None,
        })
        .unwrap();
    let manifest = result.coverage.manifest.as_ref().unwrap();
    assert!(manifest.page_count > u64::from(request.resource_policy.page_rows));
    assert!(manifest.eof_witness_sha256.is_some());
    assert_eq!(
        manifest.last_receipt_id,
        result.checkpoint.output_receipt.as_ref().unwrap().as_str()
    );
    assert!(result.coverage.pages.is_empty());
    let target = domain::structure::TargetCoverage::Namespace(result.coverage.clone());
    target.validate().unwrap();
    assert_eq!(
        serde_json::from_slice::<domain::structure::TargetCoverage>(
            &serde_json::to_vec(&target).unwrap()
        )
        .unwrap(),
        target
    );
    let mut contradictory = result.coverage.clone();
    contradictory.pages.push(domain::structure::NamespacePage {
        input_cursor: None,
        first_ordinal: 0,
        object_count: 0,
        page_sha256: manifest.last_page_sha256.clone(),
        verified: true,
        end: domain::structure::NamespacePageEnd::Eof {
            witness_sha256: manifest.eof_witness_sha256.clone().unwrap(),
        },
    });
    assert!(contradictory.validate().is_err());
    assert!(serde_json::to_vec(result).unwrap().len() as u64 <= request.resource_policy.page_bytes);
    assert!(report
        .target_results
        .iter()
        .all(|target| target.status == TargetStatus::Verified
            && target.coverage.is_complete().unwrap()));
    let mut pages = result.pages(fixture.root.path(), &fixture.cancel).unwrap();
    let mut seen = BTreeSet::new();
    let mut page_count = 0u64;
    let mut object_count = 0u64;
    while let Some(stored) = pages.next_page().unwrap() {
        page_count += 1;
        assert!(stored.page.entries.len() <= request.resource_policy.page_rows as usize);
        for entry in stored.page.entries {
            object_count += 1;
            if entry.is_file() {
                assert_eq!(entry.size, Some(bytes.len() as u64));
                assert!(seen.insert(entry.name));
            }
        }
    }
    pages.finish().unwrap();
    assert_eq!(page_count, manifest.page_count);
    assert_eq!(object_count, manifest.verified_objects);
    assert_eq!(seen, names.into_iter().collect::<BTreeSet<_>>());
    let namespace_receipt = report
        .activities
        .iter()
        .find(|activity| &activity.work_key == namespace_key)
        .unwrap()
        .output_receipt
        .as_deref()
        .unwrap();
    let projection = lineage_completion::assert_completed_projection(
        &fixture.connection,
        &owner,
        namespace_key,
        namespace_receipt,
        object_count + 1,
    );
    assert_eq!(projection.page_rows, request.resource_policy.page_rows);
    assert!(projection.page_count > u64::from(request.resource_policy.page_rows));
    let repo = persistence_sqlite::repositories::EvidenceLineageRepo::new(&fixture.connection);
    let registrations = repo.archives(&owner.key.case_id, i64::MAX as u64).unwrap();
    let registration = registrations
        .iter()
        .find(|entry| entry.seal.kind == "namespace")
        .unwrap();
    assert_eq!(registration.seal.count, object_count);
    assert_eq!(
        repo.verify_archives(&owner.key.case_id).unwrap(),
        object_count
    );
    for ordinal in [1, object_count / 2, object_count] {
        let proof = persistence_source::lineage_archive_inclusion_proof(
            fixture.root.path(),
            registration,
            ordinal,
        )
        .unwrap();
        assert_eq!(
            proof.record.execution.verification().receipt().id(),
            namespace_receipt
        );
        let identity = proof.record.version.identity();
        let head = repo
            .head(&owner.key.case_id, identity.logical_key())
            .unwrap()
            .unwrap();
        assert_eq!(&head.identity, identity);
        assert_eq!(head.ledger_sequence, registration.sequence);
    }
    let mut changed = result.clone();
    changed.coverage.manifest.as_mut().unwrap().verified_objects += 1;
    assert!(changed
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
}

#[test]
fn namespace_targets_cross_windows_without_retaining_one_source_guard_per_activity() {
    use structure_runtime::structure_runtime::{
        native_catalog::{published_source_seed, register_published_catalog},
        ExecutableRegistry,
    };

    let mut fixture = fixture::Fixture::new();
    let input = fixture.observed_directory_with_files(
        "namespace-window",
        &[("evidence.txt", b"actual namespace evidence")],
    );
    let (_, namespace, _) = fixture.namespace_targets(&input);
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.resource_policy.active_work_items = 4;
    request.resource_policy.page_rows = 9;
    request.goals = BTreeSet::from([domain::structure::StructureGoal::NamespaceQuery]);
    request.targets = (1..=9)
        .map(|page_size| {
            let mut target = namespace.clone();
            let domain::structure::TargetSelector::Namespace { query, .. } = &mut target else {
                unreachable!()
            };
            query.page_size = page_size;
            target
        })
        .collect();
    let owner = fixture.running_without_job(&request, "namespace-window");
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let seed = published_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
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
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.failed_activity_count, 0);
    assert_eq!(report.target_results.len(), 9);
    assert!(report.goals_complete(), "{:?}", report.goal_results);
    assert!(report.resident_window.peak_activities <= 4);
    assert!(report.resident_window.retained_publication_guards <= 2);
    for target in report.target_results {
        assert_eq!(target.status, TargetStatus::Verified);
        assert!(target.coverage.is_complete().unwrap());
    }
}

#[test]
fn paged_native_lineage_resumes_from_saved_manifest_without_opening_original_evidence() {
    use domain::structure::{canonical_identity, StructureAttemptRef};
    use persistence_source::analysis_results::{
        write_analysis_result_with_scope, AnalysisResultScope,
    };
    use persistence_sqlite::repositories::EvidenceLineageRepo;
    use persistence_sqlite::repositories::LineagePageRequest;
    use persistence_sqlite::repositories::ProjectionState;
    use persistence_sqlite::repositories::RunActivityUpdate;
    use persistence_sqlite::repositories::RunCheckpoint;
    use persistence_sqlite::repositories::StoredStructureReceipt;
    use persistence_sqlite::repositories::StructureReceiptRepo;
    use persistence_sqlite::repositories::StructureReceiptScope;
    use persistence_sqlite::repositories::StructureRunRepo;
    use std::collections::BTreeMap;
    use structure_runtime::{
        evidence_lineage::{
            checkpoint_for_intent, drain, prepare, recover, recover_pending_for_run,
            stage_in_transaction,
        },
        structure_runtime::{
            frontier::CapabilityIndex,
            native_discovery::{native_source_seed, register_native_discovery},
            run_resources::RunResources,
            target_control::ActivityConsumers,
            BindingContext, BindingDecision, ExecutableRegistry, ExecutionContext,
        },
    };

    let mut fixture = fixture::Fixture::new();
    let captures = discovery_fixture::images(&mut fixture, "lvm-native/shared-ext4", "pv", 1);
    let capture = &captures[0];
    let mut request = fixture.request(captures.clone());
    request.resource_policy.page_rows = 1;
    let owner = fixture.running(&request, "paged-probe-lineage");
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _scope = resources.enter();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let seed = native_source_seed(
        &fixture.connection,
        capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    capabilities.publish(seed.clone()).unwrap();
    let admitted = BTreeMap::from([(
        canonical_identity("source-capture-v1", capture).unwrap(),
        capture.clone(),
    )]);
    let operation = registry
        .get("native-probe-physical", "probe-native-source")
        .unwrap();
    let BindingDecision::Bound(activities) = operation
        .bind(&BindingContext {
            request: &request,
            changed: &seed,
            capabilities: &capabilities,
            admitted_captures: &admitted,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("the real LVM physical member must bind its native probe")
    };
    let activity = &activities[0];
    fixture.admit(&owner, activity);
    let consumers = ActivityConsumers::direct(activity).unwrap();
    let batch = source_kernel::source_runtime::VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    }))
    .unwrap();
    let input_proofs = BTreeMap::new();
    let output = operation
        .execute(
            activity,
            &ExecutionContext {
                connection: fixture.connection.read(),
                case_root: fixture.root.path(),
                request: &request,
                owner: &owner,
                batch: &batch,
                input_proofs: &input_proofs,
                cancel: &fixture.cancel,
                resources: &resources,
                consumers: &consumers,
            },
        )
        .unwrap();
    let ActivityProof::Snapshot(proof) = output.proof.as_ref() else {
        panic!("the real native probe must return its Snapshot proof")
    };
    let original_receipt_id = proof.receipt().id.clone();
    let Some(NativeActivityResult::Observation(observation)) = &output.native else {
        panic!("the LVM parser must return its actual native observations")
    };
    assert!(!observation.observations.is_empty());
    let reference = write_analysis_result_with_scope(
        fixture.root.path(),
        proof.receipt(),
        &serde_json::to_value(observation).unwrap(),
        AnalysisResultScope::VerifiedPhysical,
    )
    .unwrap();
    let prepared = prepare(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        activity,
        &output,
        &request.resource_policy,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(
        prepared.manifest().fact_count,
        observation.observations.len() as u64 + 1
    );
    assert!(prepared.manifest().page_count > 1);
    let checkpoint = prepared.checkpoint().unwrap();
    let key = activity.key().unwrap();
    output
        .proof
        .with_case_fence(&mut fixture.connection, |session| {
            session.with_immediate_tx(
                |tx| -> Result<(), structure_runtime::evidence_lineage::LineagePublicationError> {
                    StructureReceiptRepo::new(tx)
                        .insert_in_transaction(
                            &StructureReceiptScope {
                                owner: owner.clone(),
                                source_revision: capture.source.clone(),
                            },
                            &StoredStructureReceipt::Snapshot(proof.receipt().clone()),
                        )
                        .unwrap();
                    StructureRunRepo::new(tx)
        .save_checkpoint_in_transaction(
            &owner,
            &key,
            &RunCheckpoint {
                checkpoint_id: proof.receipt().id.clone(),
                payload: serde_json::json!({
                    "kind":"snapshot",
                    "reference":reference, "nativeKind":"observation", "sourceComplete":null,
                    "processingComplete":null, "analysisProfile":null,
                    "capabilities":output.capabilities, "targetResults":output.target_results,
                    "suppressedTargetResults":[], "readPlan":output.read_plan,
                    "scope":AnalysisResultScope::VerifiedPhysical,
                }),
            },
        )
        .unwrap();
                    StructureRunRepo::new(tx)
                        .save_checkpoint_in_transaction(
                            &owner,
                            &key,
                            &RunCheckpoint {
                                checkpoint_id: format!("lineage:{}", checkpoint.intent_id),
                                payload: serde_json::to_value(&checkpoint).unwrap(),
                            },
                        )
                        .unwrap();
                    StructureRunRepo::new(tx)
                        .transition_activity_in_transaction(
                            &owner,
                            RunActivityUpdate {
                                work_key: &key,
                                expected: ActivityState::Running,
                                next: ActivityState::Succeeded,
                                receipt: Some(output.proof.id()),
                                failure: None,
                            },
                        )
                        .unwrap();
                    assert_eq!(
                        stage_in_transaction(tx, &owner, activity, &output, &prepared).unwrap(),
                        checkpoint
                    );
                    output.proof.validate().unwrap();
                    Ok(())
                },
            )
        })
        .unwrap();
    drop(output);
    drop(registry);
    assert_eq!(
        checkpoint_for_intent(
            &fixture.connection,
            &fixture.case_id.0,
            &checkpoint.intent_id
        )
        .unwrap(),
        checkpoint
    );
    let mut projection = prepared.into_projection().unwrap();
    let partial = drain(
        &mut fixture.connection,
        &mut projection,
        "first-projector",
        &request.resource_policy,
        &fixture.cancel,
        Some(1),
    )
    .unwrap();
    assert!(!partial.complete);
    assert_eq!(partial.completed_pages, 1);
    let running = EvidenceLineageRepo::new(&fixture.connection)
        .projection_intent(&fixture.case_id.0, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    fixture
        .connection
        .with_immediate_tx(
            |tx| -> persistence_sqlite::repositories::LineageRepoResult<()> {
                EvidenceLineageRepo::new(tx)
                    .finish_projection_in_transaction(
                        tx,
                        running.claim.as_ref().unwrap(),
                        &running.progress,
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_millis() as u64,
                        Some("interrupted"),
                    )
                    .unwrap();
                Ok(())
            },
        )
        .unwrap();
    drop(projection);
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(
        &owner,
        domain::structure::RunState::Running,
        domain::structure::RunState::Interrupted,
    )
    .unwrap();
    let retry = domain::structure::RunOwner {
        key: owner.key.clone(),
        attempt_id: "paged-probe-lineage-retry".into(),
        owner_id: "retry-runtime-owner".into(),
    };
    runs.retry(&owner, domain::structure::RunState::Interrupted, &retry)
        .unwrap();
    assert_eq!(
        runs.get(&owner.key).unwrap().unwrap().registration.owner,
        retry
    );
    runs.transition(
        &retry,
        domain::structure::RunState::Queued,
        domain::structure::RunState::Running,
    )
    .unwrap();
    let original = fixture.root.path().join("input-0.raw");
    let offline = fixture.root.path().join("input-0.offline");
    let mut different_policy = request.resource_policy.clone();
    different_policy.page_rows += 1;
    {
        let repository = EvidenceLineageRepo::new(&fixture.connection);
        let snapshot = repository.snapshot(&fixture.case_id.0).unwrap();
        let pending = repository
            .recoverable_projections_for_run(
                &retry.key,
                structure_runtime::evidence_lineage::NATIVE_LINEAGE_PROJECTION,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as u64,
                &snapshot,
                LineagePageRequest {
                    limit: 1,
                    max_bytes: 4096,
                    cursor: None,
                },
            )
            .unwrap();
        assert_eq!(pending.items.len(), 1);
        assert_eq!(pending.items[0].intent_id, checkpoint.intent_id);
        assert_eq!(pending.items[0].state, ProjectionState::Failed);
        assert!(pending.next.is_none());
        let mut other_run = retry.key.clone();
        other_run.run_id = "independent-run-without-native-projection".into();
        assert!(repository
            .recoverable_projections_for_run(
                &other_run,
                structure_runtime::evidence_lineage::NATIVE_LINEAGE_PROJECTION,
                1,
                &snapshot,
                LineagePageRequest::default(),
            )
            .unwrap()
            .items
            .is_empty());
        std::fs::rename(&original, &offline).unwrap();
        let restored = recover(
            &fixture.connection,
            fixture.root.path(),
            &checkpoint,
            &request.resource_policy,
            &fixture.cancel,
        )
        .unwrap();
        assert!(recover(
            &fixture.connection,
            fixture.root.path(),
            &checkpoint,
            &different_policy,
            &fixture.cancel
        )
        .is_err());
        let mut changed_checkpoint = checkpoint.clone();
        changed_checkpoint.manifest_sha256.replace_range(
            ..1,
            if &checkpoint.manifest_sha256[..1] == "0" {
                "1"
            } else {
                "0"
            },
        );
        assert!(recover(
            &fixture.connection,
            fixture.root.path(),
            &changed_checkpoint,
            &request.resource_policy,
            &fixture.cancel
        )
        .is_err());
        drop(restored);
    }
    assert!(recover_pending_for_run(
        &mut fixture.connection,
        fixture.root.path(),
        &owner,
        &request.resource_policy,
        &fixture.cancel,
    )
    .is_err());
    assert!(recover_pending_for_run(
        &mut fixture.connection,
        fixture.root.path(),
        &retry,
        &different_policy,
        &fixture.cancel,
    )
    .is_err());
    let recovered_run = recover_pending_for_run(
        &mut fixture.connection,
        fixture.root.path(),
        &retry,
        &request.resource_policy,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(recovered_run.completed_intents, 1);
    assert_eq!(
        recover_pending_for_run(
            &mut fixture.connection,
            fixture.root.path(),
            &retry,
            &request.resource_policy,
            &fixture.cancel,
        )
        .unwrap()
        .completed_intents,
        0
    );
    let mut restored = recover(
        &fixture.connection,
        fixture.root.path(),
        &checkpoint,
        &request.resource_policy,
        &fixture.cancel,
    )
    .unwrap();
    let finished = drain(
        &mut fixture.connection,
        &mut restored,
        "recovered-projector",
        &request.resource_policy,
        &fixture.cancel,
        None,
    )
    .unwrap();
    assert!(finished.complete);
    assert_eq!(finished.completed_pages, finished.page_count);
    let completed = EvidenceLineageRepo::new(&fixture.connection)
        .projection_intent(&fixture.case_id.0, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(completed.state, ProjectionState::Completed);
    assert_eq!(completed.progress.completed_items, finished.page_count);
    assert!(completed.progress.cursor.is_none());
    assert_eq!(
        completed.claim.unwrap().attempt_number,
        running.claim.unwrap().attempt_number + 1
    );
    assert!(StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&retry, &original_receipt_id)
        .unwrap()
        .is_none());
    assert!(StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, &original_receipt_id)
        .unwrap()
        .is_some());
    std::fs::rename(&offline, &original).unwrap();
}

#[test]
fn registered_published_namespace_and_file_queries_need_no_import_options_or_job() {
    use structure_runtime::structure_runtime::{
        native_catalog::{
            published_source_seed, register_published_catalog, NATIVE_PUBLISHED_SOURCE_ROLE,
        },
        ExecutableRegistry,
    };
    for raw in [true, false] {
        let mut fixture = fixture::Fixture::new();
        let input = if raw {
            fixture.input("registered-iso")
        } else {
            fixture.observed_directory("registered-directory")
        };
        let (_, namespace, file) = fixture.namespace_targets(&input);
        let mut request = fixture.request(vec![input.capture.clone()]);
        request.targets = vec![namespace.clone(), file.clone()];
        request.goals = BTreeSet::from([domain::structure::StructureGoal::NamespaceQuery]);
        request.validate().unwrap();
        let owner = fixture.running_without_job(&request, "registered-query");
        let before = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        assert!(before.registration.job_id.is_none());
        assert!(before.registration.request.payload["importOptions"].is_null());
        let generation = fixture
            .root
            .path()
            .join("sources")
            .join(&input.capture.source.source_id)
            .join("source.fjall")
            .join("source-generation.manifest.json");
        let manifest = std::fs::read(&generation).unwrap();
        let seed = published_source_seed(
            &fixture.connection,
            &input.capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap();
        assert_eq!(
            seed.native_roles,
            BTreeSet::from([NATIVE_PUBLISHED_SOURCE_ROLE.into()])
        );
        assert!(!seed.capability.coverage.has_proven_portion().unwrap());
        let mut registry = ExecutableRegistry::new(8).unwrap();
        register_published_catalog(&mut registry).unwrap();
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
        let namespace_id = namespace.identity().unwrap();
        assert_eq!(
            report
                .target_results
                .iter()
                .find(|result| result.target_id == namespace_id)
                .unwrap()
                .status,
            TargetStatus::Verified
        );
        assert!(report.native_results.values().any(|result| matches!(result,
            NativeActivityResult::PublishedCatalog(result) if result.capture == input.capture)));
        assert!(!report
            .native_results
            .values()
            .any(|result| matches!(result, NativeActivityResult::Catalog(_))));
        for result in &report.target_results {
            result.validate().unwrap();
        }
        let file_id = file.identity().unwrap();
        let file_result = report
            .target_results
            .iter()
            .find(|result| result.target_id == file_id)
            .unwrap();
        assert_eq!(file_result.status, TargetStatus::UnsupportedFeature);
        assert!(file_result.evidence_ids.is_empty());
        assert_eq!(manifest, std::fs::read(generation).unwrap());
        let after = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        assert!(after.registration.job_id.is_none());
    }
}

#[test]
fn published_candidate_seeds_keep_a_stale_source_independent_from_a_readable_namespace() {
    use structure_runtime::structure_runtime::{
        native_catalog::{published_source_seed, register_published_catalog},
        ExecutableRegistry,
    };
    let mut fixture = fixture::Fixture::new();
    let changed = fixture.observed_directory("changed-published");
    let intact = fixture.observed_directory("intact-published");
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions
        .current(&fixture.case_id.0, &changed.capture.source.source_id)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId("new-native-observation".into());
    let current = revisions
        .bind(
            &fixture.case_id.0,
            &changed.capture.source.source_id,
            &content,
            true,
        )
        .unwrap();
    assert_ne!(current, changed.capture.source);
    let request = fixture.request(vec![changed.capture.clone(), intact.capture.clone()]);
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&changed.capture, &intact.capture]
        .into_iter()
        .map(|capture| published_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect::<Vec<_>>();
    assert!(seeds.iter().all(|entry| entry.capability.integrity
        == domain::structure::CapabilityIntegrity::Observed
        && !entry.capability.coverage.has_proven_portion().unwrap()));
    let owner = fixture.running_without_job(&request, "independent-published");
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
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
    assert!(report
        .activities
        .iter()
        .any(|activity| activity.state == ActivityState::Failed));
    assert!(report.native_results.values().any(|result| matches!(result,
        NativeActivityResult::Namespace(result) if result.capture == intact.capture && result.checkpoint.eof)));
    assert!(report
        .target_results
        .iter()
        .any(|result| result.status == TargetStatus::Verified));
}
use super::runtime_report_test_ext::RuntimeReportTestExt;
