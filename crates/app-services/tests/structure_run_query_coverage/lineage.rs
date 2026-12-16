use std::sync::{atomic::AtomicBool, Arc};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::evidence_lineage::{LineageDirection, LineageReadRequest};
use domain::{
    evidence_lineage::{EvidenceRef, LineageEntry, ReceiptRef},
    structure::RunState,
};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::StructureRunRepo,
};
use structure_runtime::{
    evidence_lineage_service::EvidenceLineageService,
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

use super::{active_case, query, submit, Fixture};

#[test]
fn real_target_query_resolves_its_original_receipt_and_paged_readonly_source_assessments() {
    let mut fixture = Fixture::new();
    let owner = submit(&fixture, "target-lineage-query");
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let targets = query(&fixture, &owner);
    let target = targets
        .entries
        .iter()
        .find(|target| !target.lineage_subjects.is_empty())
        .unwrap();
    let saved = StructureRunRepo::new(&fixture.connection)
        .get_target(&owner.key, &owner.attempt_id, &target.result.target_id)
        .unwrap()
        .unwrap();
    let receipt = saved
        .evidence_ids
        .iter()
        .find_map(|id| {
            StructureReceiptRepo::new(&fixture.connection)
                .get_for_run(&owner, id)
                .unwrap()
        })
        .unwrap();
    let StoredStructureReceipt::Range(receipt) = receipt else {
        panic!("actual RAW target must retain its range receipt");
    };
    let reference = ReceiptRef::from_verification(&receipt).unwrap();
    let expected =
        EvidenceRef::target(reference.generation().clone(), &target.result.target_id).unwrap();
    assert_eq!(target.lineage_subjects, [expected]);
    assert_eq!(
        target.source_lineage_subjects,
        [EvidenceRef::source_revision(receipt.source_revision.clone()).unwrap()]
    );

    let active = active_case(&fixture);
    let service = EvidenceLineageService::new();
    let mut request = LineageReadRequest {
        subject: target.lineage_subjects[0].clone(),
        direction: LineageDirection::Reverse,
        relations: vec![],
        max_depth: 8,
        max_nodes: 64,
        max_edges: 256,
        page_size: 1,
        page_bytes: 1024 * 1024,
        include_execution: true,
        cursor: None,
    };
    let mut snapshot = None;
    let mut counts = [0; 3];
    for _ in 0..256 {
        let page = service
            .get(&active, &request, transport::lineage::sizing())
            .unwrap();
        let identity = (page.manifest_sha256.clone(), page.high_water);
        if let Some(prior) = &snapshot {
            assert_eq!(prior, &identity);
        } else {
            snapshot = Some(identity);
        }
        for entry in page.entries {
            match entry {
                LineageEntry::Fact {
                    identity,
                    definition,
                    ..
                } => {
                    let stored = EvidenceLineageRepo::new(&fixture.connection)
                        .version(identity.case_id(), identity.version_id())
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        definition.confidence,
                        stored.version.definition().confidence,
                    );
                    assert_eq!(definition.subject, stored.version.definition().subject,);
                    counts[0] += 1;
                }
                LineageEntry::Support { link } => {
                    assert_eq!(link.input.case_id(), fixture.case_id.0);
                    counts[1] += 1;
                }
                LineageEntry::Execution { link } => {
                    assert_eq!(link.run_id(), owner.key.run_id);
                    assert_eq!(link.attempt().attempt_id, owner.attempt_id);
                    assert_eq!(link.verification().receipt().id(), receipt.id);
                    counts[2] += 1;
                }
                LineageEntry::Node { .. } => {}
            }
        }
        request.cursor = page.next_cursor;
        if request.cursor.is_none() {
            break;
        }
    }
    assert!(request.cursor.is_none());
    assert!(counts.iter().all(|count| *count > 0), "{counts:?}");
    let reader = persistence_sqlite::CaseReadSession::open(&active.db_path()).unwrap();
    persistence_sqlite::test_fixtures::app_services::structure::query::assert_case_notes_write_rejected(
        &reader,
    ).unwrap();
}
