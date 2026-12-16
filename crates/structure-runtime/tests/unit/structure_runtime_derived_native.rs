use crate as structure_runtime;
use persistence_sqlite::CaseReadAccess as _;
#[path = "../support/structure_runtime_derived_admission.rs"]
mod admission;
use crate::tests::{capability_index_test_ext, fixture};
#[path = "../support/structure_runtime_derived_identity.rs"]
mod identity;
#[path = "../support/structure_runtime_derived_fixture.rs"]
mod native;
#[path = "../support/structure_runtime_derived_parents.rs"]
mod parents;
#[path = "../support/resource_admission_log.rs"]
mod resource_admission_log;
use super::runs;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    sync::{atomic::AtomicBool, Arc},
};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{
    ActivityState, ByteRange, CapabilityIntegrity, CapabilityKind, ConflictReason,
    StructureAttemptRef, StructureGoal, StructureRequest, TargetFailure, TargetSelector,
    TargetStatus, VersionSelection,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo, storage_object_repo::StorageObjectRepo,
};
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::verification::VerificationBatch;
use structure_runtime::structure_runtime::{
    frontier::{CapabilityEntry, CapabilityIndex},
    registered_registry, registered_source_seed, run,
    run_resources::RunResources,
    source_scope_id,
    target_control::ActivityConsumers,
    ActivityDefinition, BindingContext, BindingDecision, ExecutionContext, RuntimeError,
    RuntimeStart,
};

use native::NativeDerived;

#[test]
fn derived_capabilities_and_successor_work_keys_are_stable_across_attempts() {
    identity::assert_stable_attempts();
}

#[test]
fn derived_range_binding_preserves_continuation_across_definition_byte_pages() {
    let mut native = NativeDerived::md();
    let (mut request, seed) = request(&native, StructureGoal::RangeRead);
    let original_page_bytes = request.resource_policy.page_bytes;
    let length = serde_json::to_vec(&activity(&request, &seed))
        .unwrap()
        .len() as u64;
    request.targets = (0..9)
        .map(|ordinal| TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range: ByteRange::new(ordinal * 512, 32).unwrap(),
        })
        .collect();
    request.resource_policy.page_bytes = length * 2 + 128;
    let registry = registered_registry().unwrap();
    let handler = registry
        .get("registered-source", "verify-derived-range")
        .unwrap();
    let captures = BTreeMap::from([(
        domain::structure::canonical_identity("source-capture-v1", &native.capture()).unwrap(),
        native.capture(),
    )]);
    let mut inputs = CapabilityIndex::new(8).unwrap();
    inputs.publish(seed.clone()).unwrap();
    let context = BindingContext {
        request: &request,
        changed: &seed,
        capabilities: &inputs,
        admitted_captures: &captures,
        source_queries: None,
    };
    let mut position = 0;
    let mut seen = BTreeSet::new();
    let mut pages = 0;
    loop {
        let page = handler.bind_page(&context, position, 4).unwrap();
        let BindingDecision::Bound(definitions) = page.decision else {
            panic!("derived ranges must bind")
        };
        assert!(!definitions.is_empty());
        assert!(definitions.len() < 4);
        assert!(
            definitions
                .iter()
                .map(|definition| serde_json::to_vec(definition).unwrap().len() as u64)
                .sum::<u64>()
                <= request.resource_policy.page_bytes
        );
        for definition in &definitions {
            assert!(seen.insert(definition.subject.identity().unwrap()));
        }
        pages += 1;
        let Some(next) = page.next_position else {
            break;
        };
        assert_eq!(next, position + definitions.len() as u32);
        position = next;
    }
    assert!(pages > 1);
    assert_eq!(
        seen,
        request
            .targets
            .iter()
            .map(|target| target.identity().unwrap())
            .collect()
    );
    request.resource_policy.page_bytes = original_page_bytes;
    request.resource_policy.active_work_items = 4;
    request.resource_policy.page_rows = 2;
    let owner = runs::running(
        &native.case.connection,
        &request,
        "derived-window",
        "attempt",
        "owner",
    );
    let report = run(
        RuntimeStart {
            connection: &mut native.case.connection,
            case_root: native.case.root.path(),
            request: &request,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            registry: &registry,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.failed_activity_count, 0);
    assert_eq!(report.activity_count, 18);
    assert!(report.resident_window.peak_activities <= 4);
    assert_eq!(report.target_results.len(), 9);
    assert!(report.goals_complete());
}

#[test]
fn registered_raw_source_keeps_its_actual_byte_oracle_and_releases_read_ownership() {
    admission::assert_raw_source_execution();
}

fn request(native: &NativeDerived, goal: StructureGoal) -> (StructureRequest, CapabilityEntry) {
    let capture = native.capture();
    let mut request = native.case.request(vec![capture.clone()]);
    request.resource_policy.readers = 4;
    let seed = registered_source_seed(
        &native.case.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    assert_eq!(seed.capability.kind, CapabilityKind::BlockRange);
    assert!(matches!(
        seed.capability.integrity,
        CapabilityIntegrity::NativeVerified { .. }
    ));
    request.goals = BTreeSet::from([goal]);
    request.version_selection = VersionSelection::Exact {
        view_id: seed.capability.view_id.clone(),
    };
    request.targets = vec![TargetSelector::Block {
        view_id: seed.capability.view_id.clone(),
        range: ByteRange::new(0, native.size.min(4 * 1024 * 1024)).unwrap(),
    }];
    (request, seed)
}

fn activity(request: &StructureRequest, seed: &CapabilityEntry) -> ActivityDefinition {
    let registry = registered_registry().unwrap();
    let mut inputs = CapabilityIndex::new(8).unwrap();
    inputs.publish(seed.clone()).unwrap();
    let handler = registry
        .get("registered-source", "verify-derived-range")
        .unwrap();
    let BindingDecision::Bound(mut definitions) = handler
        .bind(&BindingContext {
            request,
            admitted_captures: &request
                .source_scope
                .iter()
                .map(|capture| {
                    (
                        domain::structure::canonical_identity("source-capture-v1", capture)
                            .unwrap(),
                        capture.clone(),
                    )
                })
                .collect(),
            changed: seed,
            capabilities: &inputs,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("registered derived block must bind its exact version")
    };
    assert_eq!(definitions.len(), 1);
    definitions.pop().unwrap()
}

fn verify_native(native: &mut NativeDerived, goal: StructureGoal) {
    resource_admission_log::init();
    let (mut request, seed) = request(native, goal);
    request.targets = (0..native.size)
        .step_by(4 * 1024 * 1024)
        .map(|start| TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range: ByteRange::new(start, (native.size - start).min(4 * 1024 * 1024)).unwrap(),
        })
        .collect();
    let attempt = StructureAttemptRef {
        attempt_id: "native-attempt".into(),
        owner: "native-owner".into(),
    };
    let receipts = {
        let batch = if goal == StructureGoal::DeepVerify {
            VerificationBatch::new_deep(Some(attempt.clone())).unwrap()
        } else {
            VerificationBatch::new(Some(attempt.clone())).unwrap()
        }
        .with_native_trace(Arc::new(
            structure_runtime::structure_runtime::native_read_trace::NativeTraceFactory::new(
                native.case.root.path(),
                &request.resource_policy,
            )
            .unwrap(),
        ))
        .unwrap();
        let registry = registered_registry().unwrap();
        let mut reader = evidence_access::source_runtime::open_factory_with_cancel(
            &native.source.source_path,
            &native.source.kind,
            &AtomicBool::new(false),
        )
        .unwrap()
        .open_reader()
        .unwrap();
        let mut whole = Sha256::new();
        let mut receipts = Vec::new();
        let mut observed_parents = BTreeSet::new();
        for target in &request.targets {
            let TargetSelector::Block { range, .. } = target else {
                unreachable!()
            };
            let started = std::time::Instant::now();
            eprintln!(
                "native range execution starting start={} bytes={}",
                range.start(),
                range.length()
            );
            let mut selected = request.clone();
            selected.targets = vec![target.clone()];
            let definition = activity(&selected, &seed);
            let resources = RunResources::new(&selected.resource_policy).unwrap();
            let _resource_scope = resources.enter();
            let consumers = ActivityConsumers::direct(&definition).unwrap();
            let output = registry
                .get("registered-source", "verify-derived-range")
                .unwrap()
                .execute(
                    &definition,
                    &ExecutionContext {
                        connection: native.case.connection.read(),
                        case_root: native.case.root.path(),
                        request: &selected,
                        owner: &domain::structure::RunOwner {
                            key: domain::structure::RunKey {
                                case_id: selected.case_id.clone(),
                                run_id: "verify-native".into(),
                            },
                            attempt_id: attempt.attempt_id.clone(),
                            owner_id: attempt.owner.clone(),
                        },
                        batch: &batch,
                        input_proofs: &BTreeMap::new(),
                        cancel: &Arc::new(AtomicBool::new(false)),
                        resources: &resources,
                        consumers: &consumers,
                    },
                )
                .unwrap();
            eprintln!(
                "native range execution complete start={} elapsed_ms={}",
                range.start(),
                started.elapsed().as_millis()
            );
            output.validate(&definition).unwrap();
            let receipt = output.proof.read_receipt().unwrap().clone();
            let mut bytes = vec![0; range.length() as usize];
            reader.read_exact(&mut bytes).unwrap();
            whole.update(&bytes);
            assert_eq!(receipt.output_sha256, hex::encode(Sha256::digest(&bytes)));
            assert_eq!(receipt.bytes_verified, range.length());
            assert_eq!(receipt.attempt, attempt);
            assert_eq!(receipt.ranges.ranges(), &[*range]);
            let version = StorageObjectRepo::new(&native.case.connection)
                .version_for_source(&native.case.case_id.0, &native.source.id.0)
                .unwrap()
                .unwrap();
            assert_eq!(receipt.adapter_version, version.adapter_version);
            assert_eq!(receipt.dependency_revisions.len(), native.parents.len() + 1);
            for parent in &native.parents {
                assert!(receipt.dependency_revisions.contains(parent));
            }
            assert!(matches!(output.capabilities[0].capability.integrity,
            CapabilityIntegrity::NativeVerified { ref verifier_id, .. }
                if verifier_id == "registered-derived-range/1"));
            let plan = output.read_plan.as_ref().unwrap();
            plan.validate().unwrap();
            let selected = domain::structure::NativeReadPlanRef::from_plan(plan).unwrap();
            let trace = receipt.native_trace.as_ref().unwrap();
            assert_eq!(trace.selected_plan, selected);
            let mut stored =
                structure_runtime::structure_runtime::native_read_trace::NativeTraceReader::open(
                    native.case.root.path(),
                    &receipt,
                )
                .unwrap()
                .unwrap();
            assert_eq!(
                *stored.plan(&selected.sha256).unwrap(),
                *plan,
                "activity definition {} must reference the selected plan",
                definition.key().unwrap()
            );
            let mut roots = 0;
            while let Some(page) = stored.next_page().unwrap() {
                for record in &page.records {
                    if record.attempt.parent_sequence.is_none() {
                        roots += 1;
                        assert_eq!(record.attempt.plan_sha256, selected.sha256);
                        assert_eq!(record.attempt.operation_id, selected.root_operation_id);
                    }
                }
            }
            assert!(roots > 0);
            eprintln!(
                "native range oracle and trace complete start={} elapsed_ms={}",
                range.start(),
                started.elapsed().as_millis()
            );
            assert_eq!(receipt.attempt, attempt);
            assert_eq!(plan.view_id, seed.capability.view_id);
            assert_eq!(plan.target_id, target.identity().unwrap());
            assert_eq!(
                plan.operations
                    .iter()
                    .find(|node| node.id == plan.root_operation_id)
                    .unwrap()
                    .output_range,
                *range
            );
            let mut parents = plan
                .operations
                .iter()
                .filter_map(|node| {
                    if let domain::structure::ReadOperation::ReadBackingRange { backing, .. } =
                        &node.operation
                    {
                        assert!(receipt
                            .dependency_revisions
                            .contains(&backing.capture.source));
                        Some(backing.capture.source.source_id.clone())
                    } else {
                        None
                    }
                })
                .collect::<BTreeSet<_>>();
            let all_parents = native
                .parents
                .iter()
                .map(|parent| parent.source_id.clone())
                .collect();
            if parents.is_empty() {
                assert!(plan.operations.iter().any(|node| matches!(
                    &node.operation,
                    domain::structure::ReadOperation::NativeRange { capture, .. }
                        if capture == &native.capture()
                )));
                parents.extend(
                    receipt
                        .dependency_revisions
                        .iter()
                        .filter(|parent| native.parents.contains(parent))
                        .map(|parent| parent.source_id.clone()),
                );
            }
            assert!(!parents.is_empty());
            assert!(parents.is_subset(&all_parents));
            observed_parents.extend(parents);
            receipts.push(receipt);
        }
        assert_eq!(
            observed_parents,
            native
                .parents
                .iter()
                .map(|parent| parent.source_id.clone())
                .collect()
        );
        assert_eq!(hex::encode(whole.finalize()), native.expected);
        assert_eq!(reader.read(&mut [0]).unwrap(), 0);
        assert_eq!(
            batch.stats().unwrap().verified_bytes,
            native.size
                + if goal == StructureGoal::DeepVerify {
                    native.parent_bytes()
                } else {
                    0
                }
        );
        receipts
    };
    request.targets = vec![
        request.targets.first().unwrap().clone(),
        request.targets.last().unwrap().clone(),
    ];
    let receipts = receipts
        .into_iter()
        .filter(|receipt| {
            request.targets.iter().any(|target|
        matches!(target, TargetSelector::Block { range, .. } if receipt.ranges.ranges() == [*range])
    )
        })
        .collect::<Vec<_>>();
    let owner = runs::running(
        &native.case.connection,
        &request,
        "native-run",
        &attempt.attempt_id,
        &attempt.owner,
    );
    let started = std::time::Instant::now();
    eprintln!("native selected-target publication starting");
    let report = run(
        RuntimeStart {
            connection: &mut native.case.connection,
            case_root: native.case.root.path(),
            request: &request,
            registry: &registered_registry().unwrap(),
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    eprintln!(
        "native selected-target publication complete elapsed_ms={}",
        started.elapsed().as_millis()
    );
    assert_eq!(report.activities.len(), receipts.len() * 2);
    let repository =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &native.case.connection,
        );
    let mut published_receipts = BTreeSet::new();
    let mut traced_parents = BTreeSet::new();
    for record in &report.activities {
        assert_eq!(record.state, ActivityState::Succeeded);
        assert_eq!(record.owner_id, attempt.owner);
        assert_eq!(record.attempt_id, attempt.attempt_id);
        let id = record.output_receipt.as_ref().unwrap();
        if !published_receipts.insert(id.clone()) {
            continue;
        }
        let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
            actual,
        ) = repository.get_for_run(&owner, id).unwrap().unwrap()
        else {
            panic!("range activity receipt");
        };
        actual.validate().unwrap();
        let expected = receipts
            .iter()
            .find(|receipt| receipt.ranges == actual.ranges)
            .unwrap();
        assert_eq!(actual.source_revision, expected.source_revision);
        assert_eq!(actual.dependency_revisions, expected.dependency_revisions);
        assert_eq!(actual.scope_fingerprint, expected.scope_fingerprint);
        assert_eq!(actual.generation_identity, expected.generation_identity);
        assert_eq!(actual.target_fingerprint, expected.target_fingerprint);
        assert_eq!(actual.bytes_verified, expected.bytes_verified);
        assert_eq!(actual.output_sha256, expected.output_sha256);
        assert_eq!(actual.adapter_version, expected.adapter_version);
        assert_eq!(actual.policy_version, expected.policy_version);
        assert_eq!(actual.verification, expected.verification);
        assert_eq!(actual.expected_sha256, expected.expected_sha256);
        assert_eq!(actual.attempt, expected.attempt);
        let mut trace =
            structure_runtime::structure_runtime::native_read_trace::NativeTraceReader::open(
                native.case.root.path(),
                &actual,
            )
            .unwrap()
            .unwrap();
        while let Some(page) = trace.next_page().unwrap() {
            for event in &page.records {
                if let Some(backing) = &event.attempt.backing {
                    assert!(actual
                        .dependency_revisions
                        .contains(&backing.capture.source));
                    traced_parents.insert(backing.capture.source.source_id.clone());
                }
            }
        }
    }
    assert_eq!(published_receipts.len(), receipts.len());
    assert_eq!(
        traced_parents,
        native
            .parents
            .iter()
            .map(|parent| parent.source_id.clone())
            .collect()
    );
    assert_eq!(report.target_results.len(), receipts.len());
    assert!(report
        .target_results
        .iter()
        .all(|result| result.status == TargetStatus::Verified
            && result.evidence_ids.len() == 1
            && result.evidence_ids.is_subset(&published_receipts)));
    assert_eq!(report.read_plans.len(), receipts.len());
    for plan in report.read_plans.values() {
        plan.validate().unwrap();
    }
    let control = persistence_source::control::open_registered_source_db_read_only(
        &native.case.connection,
        native.case.root.path(),
        &native.source.id,
    )
    .unwrap();
    assert!(
        persistence_source::repositories::physical_content_repo::read_physical_content_binding(
            &control,
            &receipts[0].source_revision,
        )
        .is_err()
    );
    drop(control);
    for parent in &native.parents {
        let path = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
            &native.case.connection,
        )
        .source_path(&domain::DataSourceId(parent.source_id.clone()))
        .unwrap();
        std::fs::remove_file(&path).unwrap();
    }
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
}

#[test]
fn native_cross_pv_md_deep_verify_runs_from_fixed_derived_version_without_physical_manifest() {
    verify_native(&mut NativeDerived::md(), StructureGoal::DeepVerify);
}

#[test]
fn native_multi_pv_lv_range_read_runs_from_fixed_derived_version_and_releases_reports() {
    verify_native(&mut NativeDerived::lv(), StructureGoal::RangeRead);
}

#[test]
fn native_multi_pv_lv_deep_verify_counts_every_physical_ancestor_once() {
    verify_native(&mut NativeDerived::lv(), StructureGoal::DeepVerify);
}

#[test]
fn traced_lvm_deep_verification_reads_a_real_cross_pv_input_with_published_parent_metadata() {
    let mut native = NativeDerived::lv();
    let (request, seed) = request(&native, StructureGoal::DeepVerify);
    let definition = activity(&request, &seed);
    let owner = runs::running(
        &native.case.connection,
        &request,
        "traced-parent",
        "attempt",
        "owner",
    );
    let batch = VerificationBatch::new_deep(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    }))
    .unwrap()
    .with_native_trace(Arc::new(
        structure_runtime::structure_runtime::native_read_trace::NativeTraceFactory::new(
            native.case.root.path(),
            &request.resource_policy,
        )
        .unwrap(),
    ))
    .unwrap();
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let consumers = ActivityConsumers::direct(&definition).unwrap();
    let registry = registered_registry().unwrap();
    let output = registry
        .get("registered-source", "verify-derived-range")
        .unwrap()
        .execute(
            &definition,
            &ExecutionContext {
                connection: native.case.connection.read(),
                case_root: native.case.root.path(),
                request: &request,
                owner: &owner,
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel: &Arc::new(AtomicBool::new(false)),
                resources: &resources,
                consumers: &consumers,
            },
        )
        .unwrap();
    output.validate(&definition).unwrap();
    let receipt = output.proof.read_receipt().unwrap();
    assert_eq!(receipt.bytes_verified, 4 * 1024 * 1024);
    assert!(native
        .parents
        .iter()
        .all(|parent| receipt.dependency_revisions.contains(parent)));
    assert!(
        structure_runtime::structure_runtime::native_read_trace::NativeTraceReader::open(
            native.case.root.path(),
            receipt,
        )
        .unwrap()
        .is_some()
    );
    assert_eq!(
        batch.stats().unwrap().verified_bytes,
        native.parent_bytes() + receipt.bytes_verified
    );
    let mut concurrent = request.clone();
    concurrent.targets.push(TargetSelector::Block {
        view_id: seed.capability.view_id.clone(),
        range: ByteRange::new(4 * 1024 * 1024, 4 * 1024 * 1024).unwrap(),
    });
    let mut second = concurrent.clone();
    second.targets = vec![concurrent.targets[1].clone()];
    let second_definition = activity(&second, &seed);
    let second_consumers = ActivityConsumers::direct(&second_definition).unwrap();
    registry
        .get("registered-source", "verify-derived-range")
        .unwrap()
        .execute(
            &second_definition,
            &ExecutionContext {
                connection: native.case.connection.read(),
                case_root: native.case.root.path(),
                request: &second,
                owner: &owner,
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel: &Arc::new(AtomicBool::new(false)),
                resources: &resources,
                consumers: &second_consumers,
            },
        )
        .unwrap();
    drop(output);
    drop(batch);
    drop(_resource_scope);
    drop(resources);
    let concurrent_owner = runs::running(
        &native.case.connection,
        &concurrent,
        "traced-two-ranges",
        "attempt",
        "owner",
    );
    let report = run(
        RuntimeStart {
            connection: &mut native.case.connection,
            case_root: native.case.root.path(),
            request: &concurrent,
            registry: &registry,
            owner: &concurrent_owner,
            submission: &domain::structure::StructureSubmission::from_registered(&concurrent)
                .unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.target_results.len(), 2);
    assert!(report
        .target_results
        .iter()
        .all(|result| result.status == TargetStatus::Verified));
}

#[test]
fn a_real_md_parent_revision_change_revokes_an_attached_publication_guard() {
    let native = NativeDerived::md();
    let (mut request, seed) = request(&native, StructureGoal::RangeRead);
    request.resource_policy.readers = 4;
    let definition = activity(&request, &seed);
    let owner = runs::running(
        &native.case.connection,
        &request,
        "parent-fence",
        "attempt",
        "owner",
    );
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    }))
    .unwrap();
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let consumers = ActivityConsumers::direct(&definition).unwrap();
    let registry = registered_registry().unwrap();
    let output = registry
        .get("registered-source", "verify-derived-range")
        .unwrap()
        .execute(
            &definition,
            &ExecutionContext {
                connection: native.case.connection.read(),
                case_root: native.case.root.path(),
                request: &request,
                owner: &owner,
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel: &Arc::new(AtomicBool::new(false)),
                resources: &resources,
                consumers: &consumers,
            },
        )
        .unwrap();
    output.validate(&definition).unwrap();
    let receipt = output.proof.read_receipt().unwrap();
    assert!(receipt.bytes_verified > 0);
    assert!(native
        .parents
        .iter()
        .all(|parent| receipt.dependency_revisions.contains(parent)));
    let mut publication = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    publication.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(
        &publication,
        "publication",
        "Guarded publication",
    )
    .unwrap();
    let error = source_kernel::source_runtime::lease::SourcePublicationFence::with_case_guards(
        &mut publication,
        vec![output.proof.publication_guard()],
        |publication| {
            publication.with_immediate_tx(|transaction| {
                persistence_sqlite::test_fixtures::runtime::set_case_notes(
                    transaction,
                    "publication",
                    "pending",
                )?;
                let parent = &native.parents[1];
                let revisions = SourceRevisionRepo::new(&native.case.connection);
                let (_, mut content) = revisions
                    .current(&parent.case_id, &parent.source_id)
                    .unwrap();
                content.metadata_identity = Some("replaced-native-parent-metadata".into());
                content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
                revisions
                    .bind(&parent.case_id, &parent.source_id, &content, true)
                    .unwrap();
                assert!(output.proof.validate().is_err());
                Ok::<_, RuntimeError>(())
            })
        },
    )
    .unwrap_err();
    assert!(matches!(error, RuntimeError::Database(_)));
    assert!(
        persistence_sqlite::test_fixtures::runtime::case_notes(&publication, "publication")
            .unwrap()
            .is_none()
    );
    assert!(!publication.in_transaction());
    persistence_sqlite::test_fixtures::runtime::set_case_notes(
        &publication,
        "publication",
        "independent commit",
    )
    .unwrap();
}
#[test]
fn binding_an_unadmitted_real_derived_source_rejects_its_target_and_keeps_the_independent_run() {
    let mut native = NativeDerived::md();
    let independent = native
        .case
        .source("independent-binding", b"independent binding bytes");
    let mut request = native.case.request(vec![independent.clone()]);
    request.goals = [StructureGoal::RangeRead].into_iter().collect();
    let scope = source_scope_id(&request).unwrap();
    let excluded =
        registered_source_seed(&native.case.connection, &native.capture(), &scope).unwrap();
    let accepted = registered_source_seed(&native.case.connection, &independent, &scope).unwrap();
    request.targets = [&excluded, &accepted]
        .into_iter()
        .map(|entry| TargetSelector::Block {
            view_id: entry.capability.view_id.clone(),
            range: ByteRange::new(0, 16).unwrap(),
        })
        .collect();
    let owner = runs::running(
        &native.case.connection,
        &request,
        "bind-rejected",
        "attempt",
        "owner",
    );
    let registry = registered_registry().unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut native.case.connection,
            case_root: native.case.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![excluded, accepted],
        vec![],
    )
    .unwrap();
    let failed = report
        .target_results
        .iter()
        .find(|target| target.target_id == request.targets[0].identity().unwrap())
        .unwrap();
    assert_eq!(failed.status, TargetStatus::Conflicted);
    assert_eq!(
        failed.error,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::MemberIdentity
        })
    );
    assert!(failed.evidence_ids.is_empty());
    let verified = report
        .target_results
        .iter()
        .find(|target| target.target_id == request.targets[1].identity().unwrap())
        .unwrap();
    assert_eq!(verified.status, TargetStatus::Verified);
    assert_eq!(report.activities.len(), 2);
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    assert!(report
        .publication_guards
        .values()
        .all(|guard| guard.source() == &independent.source));
    let repository = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &native.case.connection,
    );
    for target in &report.target_results {
        repository.record_target(&owner, target).unwrap();
        assert_eq!(
            repository
                .get_target(&owner.key, &owner.attempt_id, &target.target_id)
                .unwrap()
                .as_ref(),
            Some(target)
        );
    }
}

#[test]
fn a_parent_revision_replacement_fails_the_derived_target_without_successful_bytes() {
    let mut native = NativeDerived::md();
    let (mut request, _) = request(&native, StructureGoal::RangeRead);
    let independent = native
        .case
        .source("independent-parent-failure", b"independent actual bytes");
    request.source_scope.push(independent.clone());
    request.version_selection = VersionSelection::Current;
    let scope = source_scope_id(&request).unwrap();
    let seed = registered_source_seed(&native.case.connection, &native.capture(), &scope).unwrap();
    let other = registered_source_seed(&native.case.connection, &independent, &scope).unwrap();
    request.targets.push(TargetSelector::Block {
        view_id: other.capability.view_id.clone(),
        range: ByteRange::new(0, 24).unwrap(),
    });
    let parent = &native.parents[0];
    let revisions = SourceRevisionRepo::new(&native.case.connection);
    let (_, mut content) = revisions
        .current(&parent.case_id, &parent.source_id)
        .unwrap();
    content.metadata_identity = Some("new-native-acquisition-state".into());
    content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    revisions
        .bind(&parent.case_id, &parent.source_id, &content, true)
        .unwrap();
    let owner = runs::running(
        &native.case.connection,
        &request,
        "replaced-input",
        "attempt",
        "owner",
    );
    let report = run(
        RuntimeStart {
            connection: &mut native.case.connection,
            case_root: native.case.root.path(),
            request: &request,
            registry: &registered_registry().unwrap(),
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed, other],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activities.len(), 3);
    let failed = report
        .target_results
        .iter()
        .find(|result| result.target_id == request.targets[0].identity().unwrap())
        .unwrap();
    assert_eq!(failed.status, TargetStatus::Conflicted);
    assert_eq!(
        failed.error,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        })
    );
    assert!(failed.evidence_ids.is_empty());
    let verified = report
        .target_results
        .iter()
        .find(|result| result.target_id == request.targets[1].identity().unwrap())
        .unwrap();
    assert_eq!(verified.status, TargetStatus::Verified);
    let stored =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &native.case.connection,
        )
        .get_for_run(&owner, verified.evidence_ids.iter().next().unwrap())
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
        receipt,
    ) = stored
    else {
        panic!("actual independent bytes");
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(b"independent actual bytes")
    );
    assert_eq!(receipt.bytes_verified, 24);
}

#[test]
fn an_exact_derived_seed_rejects_a_conflicted_storage_object_before_reading() {
    let native = NativeDerived::md();
    let (request, seed) = request(&native, StructureGoal::RangeRead);
    let definition = activity(&request, &seed);
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: "attempt".into(),
        owner: "owner".into(),
    }))
    .unwrap();
    let registry = registered_registry().unwrap();
    let version = StorageObjectRepo::new(&native.case.connection)
        .version_for_source(&native.case.case_id.0, &native.source.id.0)
        .unwrap()
        .unwrap();
    persistence_sqlite::test_fixtures::runtime::conflict_storage_object(
        &native.case.connection,
        &version.storage_object_id,
    )
    .unwrap();
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let consumers = ActivityConsumers::direct(&definition).unwrap();
    let error = registry
        .get("registered-source", "verify-derived-range")
        .unwrap()
        .execute(
            &definition,
            &ExecutionContext {
                connection: native.case.connection.read(),
                case_root: native.case.root.path(),
                request: &request,
                owner: &domain::structure::RunOwner {
                    key: domain::structure::RunKey {
                        case_id: request.case_id.clone(),
                        run_id: "conflicted-native".into(),
                    },
                    attempt_id: "attempt".into(),
                    owner_id: "owner".into(),
                },
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel: &Arc::new(AtomicBool::new(false)),
                resources: &resources,
                consumers: &consumers,
            },
        )
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RuntimeError::Target(TargetFailure::Conflicted {
            reason: ConflictReason::MemberIdentity
        })
    ));
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
}

#[test]
fn changed_exact_selection_version_parameters_and_owner_are_rejected_before_bytes() {
    admission::assert_immutable_versions_and_owner_checks();
}

#[test]
fn a_real_directory_source_has_no_registered_derived_block_capability() {
    use domain::structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent};
    use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
    use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
    let fixture = fixture::Fixture::new();
    let path = fixture.root.path().join("real-directory");
    std::fs::create_dir(&path).unwrap();
    let content = b"Actual directory evidence has no block address space";
    std::fs::write(path.join("evidence.txt"), content).unwrap();
    let source = DataSource {
        id: DataSourceId("directory".into()),
        name: "Directory".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: path,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&fixture.connection)
        .insert_with_storage(
            &fixture.case_id,
            &source,
            &persistence_source::control::source_storage(&source.id.0, None, None),
        )
        .unwrap();
    let acquisition = AcquisitionId("directory-capture".into());
    let reference = SourceRevisionRepo::new(&fixture.connection)
        .bind(
            &fixture.case_id.0,
            &source.id.0,
            &SourceRevisionContent::observed(acquisition.clone(), content.len() as u64, None),
            true,
        )
        .unwrap();
    let capture = SourceCaptureRef::new(reference, acquisition).unwrap();
    assert!(matches!(
        registered_source_seed(&fixture.connection, &capture, "directory-scope"),
        Err(RuntimeError::Target(TargetFailure::UnsupportedFeature {
            capability: CapabilityKind::BlockRange
        }))
    ));
}
use super::runtime_report_test_ext::RuntimeReportTestExt;
