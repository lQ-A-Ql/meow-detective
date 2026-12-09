use super::structure_runtime;
use std::collections::{BTreeSet, VecDeque};

use domain::evidence_lineage::{EvidenceRef, LineageDirection};
use domain::structure::{RunOwner, SourceCaptureRef};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    AdjacencyQuery, EvidenceLineageRepo, LineagePageRequest,
};
use persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt;
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use structure_runtime::evidence_lineage::{
    checkpoint_for_intent, LineageCheckpoint, LineageManifest,
};

pub fn assert_completed_projection(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    work_key: &str,
    receipt_id: &str,
    expected_facts: u64,
) -> LineageManifest {
    let saved = StructureRunRepo::new(connection)
        .latest_checkpoint(&owner.key, &owner.attempt_id, work_key)
        .unwrap()
        .unwrap();
    let checkpoint: LineageCheckpoint = serde_json::from_value(saved.payload).unwrap();
    assert_eq!(
        saved.checkpoint_id,
        format!("lineage:{}", checkpoint.intent_id)
    );
    assert_eq!(
        checkpoint_for_intent(connection, &owner.key.case_id, &checkpoint.intent_id).unwrap(),
        checkpoint
    );
    let repository = EvidenceLineageRepo::new(connection);
    let intent = repository
        .projection_intent(&owner.key.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        intent.state,
        persistence_sqlite::repositories::evidence_lineage_repo::ProjectionState::Completed
    );
    let version = repository
        .version(&owner.key.case_id, &checkpoint.assertion_version_id)
        .unwrap()
        .unwrap()
        .version;
    let manifest: LineageManifest =
        serde_json::from_value(version.definition().payload["manifest"].clone()).unwrap();
    assert_eq!(manifest.binding.owner, *owner);
    assert_eq!(manifest.binding.work_key, work_key);
    assert_eq!(manifest.binding.receipt.id(), receipt_id);
    assert_eq!(manifest.fact_count, expected_facts);
    assert!(manifest.page_count > 1);
    assert_eq!(intent.progress.completed_items, manifest.page_count);
    assert!(intent.progress.cursor.is_none());
    manifest
}

pub fn assert_artifact_file(
    connection: &rusqlite::Connection,
    artifact: &EvidenceRef,
    file: &EvidenceRef,
) {
    let repository = EvidenceLineageRepo::new(connection);
    let snapshot = repository.snapshot(artifact.case_id()).unwrap();
    let mut cursor = None;
    let mut file_inputs = 0;
    loop {
        let page = repository
            .adjacent(&AdjacencyQuery {
                subject: artifact,
                direction: LineageDirection::Reverse,
                relations: &[],
                snapshot: &snapshot,
                page: LineagePageRequest {
                    limit: 1,
                    cursor,
                    ..Default::default()
                },
            })
            .unwrap();
        for link in page.items {
            if link.input.kind() == domain::evidence_lineage::EvidenceKind::File {
                assert_eq!(&link.input, file);
                file_inputs += 1;
            }
        }
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(file_inputs, 1);
}

pub fn assert_automatic_sources(
    connection: &rusqlite::Connection,
    subject: &EvidenceRef,
    originals: &[SourceCaptureRef],
    receipt_id: &str,
) -> BTreeSet<String> {
    let repository = EvidenceLineageRepo::new(connection);
    let snapshot = repository.snapshot(subject.case_id()).unwrap();
    let expected = originals
        .iter()
        .map(|capture| {
            EvidenceRef::source_revision(capture.source.clone())
                .unwrap()
                .canonical_id()
                .unwrap()
        })
        .collect::<BTreeSet<_>>();
    let mut found = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut assertions = BTreeSet::new();
    let mut versions = BTreeSet::new();
    let mut pending = VecDeque::from([subject.clone()]);
    let mut own_receipt = false;
    while let Some(reference) = pending.pop_front() {
        let id = reference.canonical_id().unwrap();
        if !visited.insert(id.clone()) {
            continue;
        }
        if expected.contains(&id) {
            found.insert(id);
        }
        let mut cursor = None;
        loop {
            let page = repository
                .adjacent(&AdjacencyQuery {
                    subject: &reference,
                    direction: LineageDirection::Reverse,
                    relations: &[],
                    snapshot: &snapshot,
                    page: LineagePageRequest {
                        cursor,
                        ..Default::default()
                    },
                })
                .unwrap();
            for link in page.items {
                assert_eq!(link.subject, reference);
                assert_eq!(link.assertion.case_id(), subject.case_id());
                let input = link.input;
                pending.push_back(input.clone());
                if !assertions.insert(link.assertion.version_id().to_owned()) {
                    continue;
                }
                let version = repository
                    .version(subject.case_id(), link.assertion.version_id())
                    .unwrap()
                    .unwrap()
                    .version;
                version.validate().unwrap();
                assert_eq!(version.definition().subject, reference);
                assert!(version.definition().fixed_inputs.contains(&input));
                if let Some(object) = reference.object_version_id() {
                    assert!(!version.definition().native_versions.is_empty());
                    versions.insert(object.0.clone());
                }
                let assertion = EvidenceRef::assertion(link.assertion).unwrap();
                let mut execution_cursor = None;
                let mut executions = 0;
                loop {
                    let page = repository
                        .executions(
                            &assertion,
                            &snapshot,
                            LineagePageRequest {
                                cursor: execution_cursor,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    for execution in page.items {
                        let receipt = execution.verification().receipt();
                        let native = repository.native_receipt(receipt).unwrap();
                        let native_id = match &native {
                            StoredStructureReceipt::Range(value) => &value.id,
                            StoredStructureReceipt::Snapshot(value) => &value.id,
                        };
                        assert_eq!(native_id, receipt.id());
                        if reference == *subject && receipt.id() == receipt_id {
                            assert_eq!(receipt.generation(), subject.generation().unwrap());
                            own_receipt = true;
                        }
                        executions += 1;
                    }
                    execution_cursor = page.next;
                    if execution_cursor.is_none() {
                        break;
                    }
                }
                assert!(
                    executions > 0,
                    "automatic facts require actual execution receipts"
                );
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
    }
    assert!(
        own_receipt,
        "the output fact must retain its actual activity receipt"
    );
    assert_eq!(
        found, expected,
        "every original member must remain queryable"
    );
    versions
}
