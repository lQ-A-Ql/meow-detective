use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    ActivityState, ByteRange, RunOwner, StructureGoal, StructureRequest, StructureSubmission,
    TargetSelector,
};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo,
    structure_activity_repo::ActivityRecord,
    structure_run_repo::{RunActivityRegistration, RunPageRequest, StructureRunRepo},
};

use crate::structure_runtime::{
    frontier::CapabilityIndex, registered_registry, registered_source_seed, run, source_scope_id,
    BindingContext, BindingDecision, CapabilityEntry, RuntimeReport, RuntimeStart,
};
use crate::tests::{fixture::Fixture, runs};

fn execute(
    fixture: &Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
) -> Result<RuntimeReport, crate::structure_runtime::RuntimeError> {
    run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            registry: &registered_registry().unwrap(),
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        request
            .source_scope
            .iter()
            .map(|capture| {
                registered_source_seed(
                    &fixture.connection,
                    capture,
                    &source_scope_id(request).unwrap(),
                )
                .unwrap()
            })
            .collect(),
        vec![],
    )
}

fn register_consumer(
    fixture: &Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
    entry: &CapabilityEntry,
) -> String {
    let registry = registered_registry().unwrap();
    let captures = request
        .source_scope
        .iter()
        .map(|capture| {
            (
                domain::structure::canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let BindingDecision::Bound(mut definitions) = registry
        .get("registered-source", "complete-block-target")
        .unwrap()
        .bind(&BindingContext {
            request,
            changed: entry,
            capabilities: &CapabilityIndex::with_limits(8, 32).unwrap(),
            admitted_captures: &captures,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("actual range consumer")
    };
    let definition = definitions.remove(0);
    let key = definition.key().unwrap();
    StructureRunRepo::new(&fixture.connection)
        .register_activities(
            owner,
            &[RunActivityRegistration {
                activity: ActivityRecord {
                    case_id: owner.key.case_id.clone(),
                    run_id: owner.activity_run_id().unwrap(),
                    work_key: key.clone(),
                    attempt_id: owner.attempt_id.clone(),
                    owner_id: owner.owner_id.clone(),
                    definition_sha256: definition.definition_digest().unwrap(),
                    input_capability_ids: definition.work.input_capability_versions.clone(),
                    target_id: definition.subject.identity().unwrap(),
                    state: ActivityState::Pending,
                    output_receipt: None,
                    failure: None,
                },
                definition: serde_json::to_value(&definition).unwrap(),
                dependencies: definition.dependencies,
            }],
        )
        .unwrap();
    key
}

#[test]
fn queued_consumer_recovers_after_its_original_canonical_publication_without_reexecution() {
    let fixture = Fixture::new();
    let bytes = b"original evidence with an already published receipt";
    let capture = fixture.source("publication-recovery", bytes);
    let mut request = fixture.request(vec![capture]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    request.targets = vec![TargetSelector::Block {
        view_id: domain::structure::canonical_identity(
            "registered-source-view-v1",
            &request.source_scope[0],
        )
        .unwrap(),
        range: ByteRange::new(0, bytes.len() as u64).unwrap(),
    }];
    request.resource_policy.page_rows = 1;
    request.resource_policy.active_work_items = 4;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "publication-recovery",
        "attempt",
        "owner",
    );
    fixture.connection.execute_batch(
        "CREATE TEMP TRIGGER reject_canonical_page BEFORE INSERT ON execution_evidence_links
         WHEN EXISTS(SELECT 1 FROM provenance_assertion_versions version
             WHERE version.case_id=NEW.case_id
                AND version.version_id=json_extract(NEW.link_json,'$.subject.identity.versionId')
                AND json_extract(version.version_json,'$.definition.predicate')<>'sealed-native-execution-facts')
         BEGIN SELECT RAISE(ABORT,'canonical page unavailable'); END;",
    ).unwrap();
    assert!(execute(&fixture, &request, &owner).is_err());
    let runs = StructureRunRepo::new(&fixture.connection);
    let saved = runs
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(
        saved.entries.iter().all(|entry| {
            entry.registration.definition["work"]["operationId"] != "complete-block-target"
        }),
        "consumer appeared before its recovered capability was scheduled"
    );
    let original = &saved
        .entries
        .iter()
        .find(|entry| entry.registration.activity.state == ActivityState::Succeeded)
        .unwrap()
        .registration
        .activity;
    let receipt = original.output_receipt.as_ref().unwrap();
    assert!(runs
        .activity_lineage_pending(&owner, &original.work_key)
        .unwrap());
    let output = runs
        .get_checkpoint(&owner.key, &owner.attempt_id, &original.work_key, receipt)
        .unwrap()
        .unwrap();
    let entry: CapabilityEntry =
        serde_json::from_value(output.payload["capabilities"][0].clone()).unwrap();
    let consumer = register_consumer(&fixture, &request, &owner, &entry);
    fixture
        .connection
        .execute_batch("DROP TRIGGER reject_canonical_page")
        .unwrap();
    let transaction = fixture.connection.unchecked_transaction().unwrap();
    let lineage = EvidenceLineageRepo::new(&transaction);
    let intent_id: String = transaction
        .query_row(
            "SELECT intent_id FROM lineage_projection_intents WHERE state='running'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let intent = lineage
        .projection_intent(&owner.key.case_id, &intent_id)
        .unwrap()
        .unwrap();
    lineage
        .finish_projection_in_transaction(
            &transaction,
            intent.claim.as_ref().unwrap(),
            &intent.progress,
            chrono::Utc::now().timestamp_millis() as u64,
            Some("publication_write_failed"),
        )
        .unwrap();
    transaction.commit().unwrap();
    fixture.connection.execute_batch(
        "CREATE TEMP TRIGGER require_canonical_before_consumer BEFORE UPDATE OF state ON structure_activities
         WHEN NEW.state='running' AND EXISTS(SELECT 1 FROM lineage_projection_intents WHERE state<>'completed')
         BEGIN SELECT RAISE(ABORT,'consumer started before canonical publication'); END;",
    ).unwrap();
    let report = execute(&fixture, &request, &owner).unwrap();
    let persisted = runs
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .into_iter()
        .map(|entry| {
            (
                entry.registration.activity.work_key,
                entry.registration.activity.state,
            )
        })
        .collect::<Vec<_>>();
    let consumer_report = report
        .activities
        .iter()
        .find(|activity| activity.work_key == consumer)
        .unwrap();
    assert_eq!(consumer_report.state, ActivityState::Succeeded);
    assert_eq!(consumer_report.output_receipt.as_ref(), Some(receipt));
    let producer_record = persisted
        .iter()
        .find(|(key, _)| key == &original.work_key)
        .unwrap();
    assert_eq!(producer_record.1, ActivityState::Succeeded);
    let consumer_record = persisted.iter().find(|(key, _)| key == &consumer).unwrap();
    assert_eq!(consumer_record.1, ActivityState::Succeeded);
    let executions = |connection: &rusqlite::Connection| {
        connection
            .query_row(
                "SELECT count(*) FROM execution_evidence_links WHERE run_id=?1 AND work_key=?2",
                [&owner.key.run_id, &original.work_key],
                |row| row.get::<_, u64>(0),
            )
            .unwrap()
    };
    let published = executions(&fixture.connection);
    assert!(published > 0);
    execute(&fixture, &request, &owner).unwrap();
    assert_eq!(executions(&fixture.connection), published);
    assert!(!runs
        .activity_lineage_pending(&owner, &original.work_key)
        .unwrap());
}
