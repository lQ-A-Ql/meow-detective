use crate::catalog_fixture;
#[path = "../support/native_pool_rbd_fixture.rs"]
mod rbd_fixture;

use std::collections::BTreeSet;

use domain::structure::{
    ByteRange, NativeObjectReadState, NativeReadObservation, StructureGoal, StructureSubmission,
    TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use structure_runtime::structure_runtime::native_source_seed;
use structure_runtime::structure_runtime::register_native_catalog;
use structure_runtime::structure_runtime::register_native_ceph;
use structure_runtime::structure_runtime::register_native_discovery;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::registered_source_seed;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeCephResult;
use structure_runtime::structure_runtime::NativeTraceOutcome;
use structure_runtime::structure_runtime::NativeTraceReader;
use structure_runtime::structure_runtime::RuntimeStart;

#[test]
fn native_three_osd_rbd_records_real_object_versions_sparse_proofs_and_leaf_reads() {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
    let started = std::time::Instant::now();
    let mut fixture = catalog_fixture::Fixture::new();
    let inputs = rbd_fixture::inputs(&mut fixture);
    eprintln!(
        "stage-d RBD native inputs ready elapsed_ms={}",
        started.elapsed().as_millis()
    );
    let mut request = fixture.request(inputs.iter().map(|input| input.capture.clone()).collect());
    request.resource_policy.bytes = 1536 * 1024 * 1024;
    request.resource_policy.readers = 8;
    request.resource_policy.active_work_items = 64;
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, inputs, None, None).unwrap();
    register_native_ceph(&mut registry).unwrap();
    let owner = fixture.running(&request, "stage-d-native-ceph");
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    eprintln!(
        "stage-d RBD reconstruction finished elapsed_ms={} failed={} unavailable={:?}",
        started.elapsed().as_millis(),
        report.failed_activity_count,
        report.unavailable_activities
    );
    let incomplete = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Discovery(discovery)) => Some(discovery),
            _ => None,
        })
        .flat_map(|discovery| &discovery.rbd)
        .filter(|plan| !plan.coverage.is_complete())
        .count();
    assert_eq!(incomplete, 2);
    assert_eq!(report.failed_activity_count, 0);
    assert!(report
        .target_results
        .iter()
        .all(|target| target.status == TargetStatus::Verified));
    let result = report
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Rbd(result)) => Some(result),
            _ => None,
        })
        .expect("native OSD set must publish the actual RBD image");
    assert_eq!(result.inputs.len(), 3);
    assert!(result.plan.coverage.is_complete());
    let parents = result
        .inputs
        .iter()
        .map(|input| input.capture.clone())
        .collect::<Vec<_>>();
    let capture = result.capture.clone();
    let expected = rbd_fixture::image_bytes();
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    request.resource_policy.readers = 8;
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets = vec![TargetSelector::Block {
        view_id: seed.capability.view_id.clone(),
        range: ByteRange::new(0, expected.len() as u64).unwrap(),
    }];
    let owner = fixture.running(&request, "stage-d-native-rbd-read");
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registered_registry().unwrap(),
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    eprintln!(
        "stage-d RBD range finished elapsed_ms={} failed={}",
        started.elapsed().as_millis(),
        report.failed_activity_count
    );
    assert_eq!(
        report.failed_activity_count, 0,
        "{:?} {:?}",
        report.target_results, report.unavailable_activities
    );
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let id = report.target_results[0].evidence_ids.iter().next().unwrap();
    let StoredStructureReceipt::Range(receipt) = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, id)
        .unwrap()
        .unwrap()
    else {
        panic!("range receipt")
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&expected)
    );
    let mut trace = NativeTraceReader::open(fixture.root.path(), &receipt)
        .unwrap()
        .unwrap();
    let mut devices = BTreeSet::new();
    let mut device_ranges = vec![];
    let mut objects = 0;
    let mut holes = 0;
    while let Some(page) = trace.next_page().unwrap() {
        for record in &page.records {
            let NativeTraceOutcome::Succeeded { result } = &record.outcome else {
                panic!("native RBD read failed")
            };
            let range = record.attempt.range;
            assert_eq!(
                result.output_sha256,
                infrastructure::hashing::sha256_bytes(
                    &expected[range.start() as usize..range.end() as usize]
                )
            );
            for read in record.attempt.native_reads.as_ref().unwrap() {
                match read {
                    NativeReadObservation::Device {
                        source,
                        error_kind,
                        bytes_read,
                        range,
                        ..
                    } => {
                        assert!(error_kind.is_none());
                        assert!(*bytes_read > 0);
                        devices.insert(source.source_id.clone());
                        device_ranges.push((source.clone(), *range));
                    }
                    NativeReadObservation::RbdObject {
                        state,
                        sources,
                        object_versions,
                        ..
                    } => {
                        assert_eq!(sources.len(), 3);
                        if *state == NativeObjectReadState::ProvenSparse {
                            holes += 1;
                            assert!(object_versions.is_empty());
                        } else {
                            objects += 1;
                            assert_eq!(object_versions.len(), 3);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(devices.len(), 3);
    assert!(objects > 1 && holes > 1);
    let repo = EvidenceLineageRepo::new(&fixture.connection);
    let ids = persistence_sqlite::test_fixtures::native_content_assertion_ids(
        &fixture.connection,
        &fixture.case_id.0,
    )
    .unwrap();
    let facts = ids
        .into_iter()
        .map(|id| repo.version(&fixture.case_id.0, &id).unwrap().unwrap())
        .filter(|fact| fact.version.definition().subject.source() == Some(&capture.source))
        .collect::<Vec<_>>();
    assert!(!facts.is_empty());
    assert!(facts
        .iter()
        .all(|fact| !fact.version.definition().native_versions.is_empty()
            && !fact.version.definition().support_groups.is_empty()));
    rbd_fixture::verify_cached_versions(&fixture, &capture, &expected);
    rbd_fixture::verify_unsupported_contexts(&fixture, &parents);
    rbd_fixture::verify_lineage_change(&fixture, &capture);
    rbd_fixture::verify_corrupt_native_data(&fixture, &capture, &expected, &device_ranges);
    eprintln!("stage-d RBD objects={objects} sparse_objects={holes} devices={} content_facts={} elapsed_ms={}", devices.len(), facts.len(), started.elapsed().as_millis());
}

#[test]
fn incomplete_rbd_reports_only_the_largest_observed_member_set() {
    let mut fixture = catalog_fixture::Fixture::new();
    let inputs = rbd_fixture::inputs(&mut fixture)
        .into_iter()
        .take(2)
        .collect::<Vec<_>>();
    let mut request = fixture.request(inputs.iter().map(|input| input.capture.clone()).collect());
    request.resource_policy.bytes = 1536 * 1024 * 1024;
    request.resource_policy.active_work_items = 64;
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, inputs, None, None).unwrap();
    register_native_ceph(&mut registry).unwrap();
    let owner = fixture.running(&request, "stage-d-native-ceph-incomplete");
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    let plans = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Discovery(discovery)) => {
                Some(&discovery.rbd)
            }
            _ => None,
        })
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(plans.len(), 2);
    let largest = plans.iter().max_by_key(|plan| plan.inputs.len()).unwrap();
    assert_eq!(largest.inputs.len(), 2);
    let target = structure_runtime::structure_runtime::rbd_plan_target(largest).unwrap();
    assert_eq!(report.failed_activity_count, 1);
    let failures = report
        .target_results
        .iter()
        .filter(|result| result.status != TargetStatus::Verified)
        .collect::<Vec<_>>();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].target_id, target.identity().unwrap());
    assert_eq!(
        failures[0].error,
        Some(domain::structure::TargetFailure::MissingEvidence {
            requirement: domain::structure::EvidenceRequirement::Member,
        })
    );
    assert!(!report
        .native_results
        .values()
        .any(|result| matches!(result, NativeActivityResult::Ceph(NativeCephResult::Rbd(_)))));
}
