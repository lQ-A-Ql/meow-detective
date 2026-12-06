use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    evidence_lineage::AssertionSemanticVersion,
    structure::{
        ByteRange, SourceCaptureRef, StructureGoal, StructureSubmission, TargetSelector,
        TargetStatus, VerificationReceipt,
    },
};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
};
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeStart,
};

use super::fixture::Fixture;

pub struct Execution {
    pub receipt: VerificationReceipt,
    pub facts: Vec<AssertionSemanticVersion>,
}

pub fn execute(
    case: &Fixture,
    capture: SourceCaptureRef,
    range: ByteRange,
    expected: &[u8],
) -> Execution {
    let started = std::time::Instant::now();
    let mut request = case.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    request.resource_policy.readers = 8;
    let seed = registered_source_seed(
        &case.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets = vec![TargetSelector::Block {
        view_id: seed.capability.view_id.clone(),
        range,
    }];
    let owner = super::runs::running(
        &case.connection,
        &request,
        "stage-b",
        "stage-b-attempt",
        "stage-b-owner",
    );
    eprintln!(
        "stage-b execution starting source={} start={} bytes={}",
        capture.source.source_id,
        range.start(),
        range.length()
    );
    let report = run(
        RuntimeStart {
            connection: &case.connection,
            case_root: case.root.path(),
            request: &request,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            registry: &registered_registry().unwrap(),
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    eprintln!(
        "stage-b execution complete elapsed_ms={}",
        started.elapsed().as_millis()
    );
    assert_eq!(
        report.failed_activity_count, 0,
        "{:?} {:?}",
        report.target_results, report.unavailable_activities
    );
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let id = report.target_results[0].evidence_ids.iter().next().unwrap();
    let StoredStructureReceipt::Range(receipt) = StructureReceiptRepo::new(&case.connection)
        .get_for_run(&owner, id)
        .unwrap()
        .unwrap()
    else {
        panic!("range receipt")
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(expected)
    );
    assert_eq!(receipt.bytes_verified, range.length());
    let repository = EvidenceLineageRepo::new(&case.connection);
    let mut statement = case
        .connection
        .prepare(
            "SELECT version_id FROM provenance_assertion_versions
         WHERE case_id=?1 AND json_extract(version_json,'$.definition.predicate') IN
         ('native-operation-content','native-range-content','native-read-attempt')
         ORDER BY ledger_sequence",
        )
        .unwrap();
    let ids = statement
        .query_map([&case.case_id.0], |row| row.get::<_, String>(0))
        .unwrap();
    let facts = ids
        .map(|id| {
            repository
                .version(&case.case_id.0, &id.unwrap())
                .unwrap()
                .unwrap()
                .version
        })
        .collect();
    Execution { receipt, facts }
}
