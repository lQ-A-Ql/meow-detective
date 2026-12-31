use domain::{
    investigation::{JudgmentDecision, RelationObservation, StorageReference, TopologyJudgment},
    structure::{AcquisitionId, SourceRevisionContent},
};
use persistence_sqlite::{
    repositories::{
        LedgerRepo, SourceRevisionRepo, TopologyMembershipRecord, TopologyMembershipRepo,
        TopologyProjectionRepo, TopologyScopeRecord,
    },
    test_fixtures::{delete_source_record, insert_case, insert_source},
    CaseWriteSession,
};

fn member(connection: &CaseWriteSession, id: &str, confidence: &str) {
    member_with_relations(connection, id, confidence, &[]);
}

fn member_with_relations(
    connection: &CaseWriteSession,
    id: &str,
    confidence: &str,
    relations: &[RelationObservation],
) {
    insert_source(connection, "case", id, id, "raw", &format!("{id}.raw")).unwrap();
    let revision = SourceRevisionRepo::new(connection)
        .bind(
            "case",
            id,
            &SourceRevisionContent::observed(AcquisitionId(id.into()), 4096, None),
            true,
        )
        .unwrap();
    TopologyMembershipRepo::new(connection)
        .insert(&TopologyMembershipRecord {
            scope_id: "ceph-cluster".into(),
            data_source_id: id.into(),
            role: "storage_node".into(),
            member_index: None,
            confidence: confidence.into(),
            provenance_json: serde_json::json!({
                "projection": "native-source-topology",
                "sourceRevision": revision,
                "relations": relations,
                "assertionVersionId": domain::structure::canonical_identity("inventory", &revision).unwrap()
            })
            .to_string(),
        })
        .unwrap();
}

fn cluster() -> TopologyScopeRecord {
    TopologyScopeRecord {
        id: "ceph-cluster".into(),
        case_id: "case".into(),
        scope_kind: "ceph".into(),
        name: "Ceph".into(),
        identity_state: "candidate".into(),
        identity_fingerprint: None,
        status: "partial".into(),
        evidence_completeness: "partial".into(),
        diagnostics_json: "[]".into(),
    }
}

#[test]
fn snapshot_review_is_case_scoped_versioned_and_audited() {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Case").unwrap();
    let scope = cluster();
    let repository = TopologyProjectionRepo::new(&connection);
    repository.project_scope(&scope).unwrap();
    member(&connection, "disk-one", "proven");
    repository.snapshot_scope(&scope).unwrap();
    repository.snapshot_scope(&scope).unwrap();
    let first = repository.list_snapshots("case", None, true).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].history_count, 0);
    let mut judgment = TopologyJudgment {
        snapshot_id: first[0].id.clone(),
        source_id: "disk-one".into(),
        target_id: scope.id.clone(),
        valid_from: None,
        valid_until: None,
        role: "storage_node".into(),
        decision: JudgmentDecision::Confirm,
        actor: "examiner".into(),
        reason: "Reviewed OSD identity".into(),
        previous_event: None,
    };
    let event = repository.record_judgment("case", &judgment).unwrap();
    assert!(repository.record_judgment("case", &judgment).is_err());
    assert!(repository.record_judgment("other", &judgment).is_err());
    member(&connection, "disk-two", "candidate");
    repository.snapshot_scope(&scope).unwrap();
    let current = repository.list_snapshots("case", None, false).unwrap();
    assert_eq!(current.len(), 1);
    let current = &current[0];
    assert_eq!(current.members.len(), 2);
    assert_eq!(current.history_count, 1);
    assert_ne!(first[0].id, current.id);
    assert_eq!(
        current.review_state(&current.judgments[0]),
        "REVIEW_REQUIRED"
    );
    judgment.previous_event = Some(event);
    assert!(repository.record_judgment("case", &judgment).is_err());
    judgment.snapshot_id = current.id.clone();
    judgment.decision = JudgmentDecision::Reject;
    judgment.reason = "Disputed membership".into();
    let disputed = repository.record_judgment("case", &judgment).unwrap();
    let history = repository.list_snapshots("case", None, true).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        history[0].review_state(&history[0].judgments[0]),
        "JUDGMENT_CONFLICT"
    );
    assert_eq!(
        history[1].review_state(&history[1].judgments[0]),
        "RECORDED"
    );
    judgment.previous_event = Some(disputed);
    judgment.decision = JudgmentDecision::Revoke;
    repository.record_judgment("case", &judgment).unwrap();
    delete_source_record(&connection, "disk-two").unwrap();
    assert!(repository
        .list_snapshots("case", None, false)
        .unwrap()
        .is_empty());
    let history = repository.list_snapshots("case", None, true).unwrap();
    assert_eq!(history[0].review_state(&history[0].judgments[0]), "REVOKED");
    assert!(history.iter().all(|item| item.history_count == 2));
    repository.snapshot_scope(&scope).unwrap();
    let reactivated = repository.list_snapshots("case", None, false).unwrap();
    assert_eq!(reactivated[0].id, first[0].id);
    assert_eq!(reactivated[0].judgments[0].sequence, event);
    assert_eq!(
        reactivated[0].review_state(&reactivated[0].judgments[0]),
        "RECORDED"
    );
    judgment.snapshot_id = reactivated[0].id.clone();
    judgment.previous_event = Some(event);
    repository.record_judgment("case", &judgment).unwrap();
    member(&connection, "disk-three", "candidate");
    repository.snapshot_scope(&scope).unwrap();
    let next = repository.list_snapshots("case", None, false).unwrap();
    assert!(next[0].judgments.is_empty());
    judgment.snapshot_id = next[0].id.clone();
    judgment.previous_event = None;
    judgment.decision = JudgmentDecision::Confirm;
    repository.record_judgment("case", &judgment).unwrap();
    repository.cleanup_source("case", "disk-three").unwrap();
    assert!(repository
        .list_snapshots("case", None, false)
        .unwrap()
        .is_empty());
    assert_eq!(
        repository.list_snapshots("case", None, true).unwrap().len(),
        3
    );
    assert!(
        LedgerRepo::new(&connection)
            .verify(Some("case"))
            .unwrap()
            .valid
    );
}

#[test]
fn host_versions_ignore_absent_values_and_preserve_conflicts_across_duplicate_proofs() {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Case").unwrap();
    let scope = cluster();
    let repo = TopologyProjectionRepo::new(&connection);
    repo.project_scope(&scope).unwrap();
    let proof = |id: usize, version: Option<&str>| RelationObservation {
        source_id: "host".into(),
        target_id: "vm".into(),
        role: "hosts".into(),
        source_label: "Host".into(),
        target_label: "VM".into(),
        confidence: "proven".into(),
        file_id: Some(format!("config-{id}")),
        version: version.map(str::to_owned),
        observed_at: None,
        storage: None,
    };
    let mut observations = vec![proof(0, None)];
    observations.extend((1..=512).map(|i| proof(i, Some("same"))));
    observations.push(proof(1, Some("same")));
    member_with_relations(&connection, "one", "proven", &observations);
    let hosts = || {
        repo.snapshot_scope(&scope).unwrap();
        repo.list_snapshots("case", None, false)
            .unwrap()
            .remove(0)
            .relations
            .into_iter()
            .find(|item| item.role == "hosts")
            .unwrap()
    };
    let same = hosts();
    assert_eq!(same.confidence, "proven");
    assert_eq!(same.evidence.len(), 513);
    member_with_relations(
        &connection,
        "two",
        "proven",
        &[proof(513, Some("different"))],
    );
    let conflict = hosts();
    assert_eq!(conflict.confidence, "conflicted");
    assert_eq!(conflict.evidence.len(), 514);
}

#[test]
fn snapshot_review_preserves_proofs_periods_and_unmatched_endpoints() {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Case").unwrap();
    let scope = cluster();
    let repo = TopologyProjectionRepo::new(&connection);
    repo.project_scope(&scope).unwrap();
    let mut edge = RelationObservation {
        source_id: "node-1".into(),
        target_id: "vm-1".into(),
        role: "hosts".into(),
        source_label: "node".into(),
        target_label: "vm".into(),
        confidence: "proven".into(),
        file_id: Some("config".into()),
        version: Some("generation-1".into()),
        observed_at: Some(10),
        storage: None,
    };
    let storage = RelationObservation {
        source_id: "vm-1".into(),
        target_id: "image".into(),
        role: "consumes_storage".into(),
        storage: Some(StorageReference::Rbd {
            fsid: "cluster".into(),
            pool: Some(3),
            image: "image".into(),
        }),
        ..edge.clone()
    };
    member_with_relations(&connection, "one", "proven", &[edge.clone(), storage]);
    member_with_relations(&connection, "two", "proven", &[edge.clone()]);
    repo.snapshot_scope(&scope).unwrap();
    repo.refresh_storage_relations("case", &["one"]).unwrap();
    let snapshot = |history| {
        repo.list_snapshots("case", None, history)
            .unwrap()
            .remove(0)
    };
    let first = snapshot(false);
    assert_eq!(first.history_count, 0);
    let vm = first.relations.iter().find(|r| r.role == "hosts").unwrap();
    assert_eq!(vm.evidence.len(), 2);
    assert_eq!(vm.confidence, "proven");
    let image = first
        .relations
        .iter()
        .find(|r| r.target_id == "image")
        .unwrap();
    assert_eq!(image.confidence, "candidate");
    assert_eq!(image.storage_version, None);
    let mut judgment = TopologyJudgment {
        snapshot_id: first.id,
        source_id: vm.source_id.clone(),
        target_id: vm.target_id.clone(),
        role: vm.role.clone(),
        valid_from: Some(10),
        valid_until: Some(10),
        decision: JudgmentDecision::Confirm,
        actor: "examiner".into(),
        reason: "Reviewed node configuration".into(),
        previous_event: None,
    };
    assert!(repo.record_judgment("case", &judgment).is_err());
    judgment.valid_from = Some(5);
    let event = repo.record_judgment("case", &judgment).unwrap();
    let current = snapshot(false);
    assert_eq!(
        current.review_state(&current.judgments[0]),
        "OUTSIDE_PERIOD"
    );
    judgment.previous_event = Some(event);
    judgment.valid_from = Some(10);
    judgment.valid_until = None;
    std::mem::swap(&mut judgment.source_id, &mut judgment.target_id);
    assert!(repo.record_judgment("case", &judgment).is_err());
    std::mem::swap(&mut judgment.source_id, &mut judgment.target_id);
    let event = repo.record_judgment("case", &judgment).unwrap();
    let current = snapshot(false);
    assert_eq!(current.review_state(&current.judgments[0]), "RECORDED");
    edge.version = Some("generation-2".into());
    member_with_relations(&connection, "three", "proven", &[edge]);
    repo.snapshot_scope(&scope).unwrap();
    let conflicted = snapshot(false);
    assert_eq!(
        conflicted.review_state(&conflicted.judgments[0]),
        "JUDGMENT_CONFLICT"
    );
    for id in ["one", "two", "three"] {
        delete_source_record(&connection, id).unwrap();
    }
    member(&connection, "four", "proven");
    repo.snapshot_scope(&scope).unwrap();
    let current = snapshot(false);
    assert_eq!(
        current.review_state(&current.judgments[0]),
        "UNMATCHED_ENDPOINT"
    );
    judgment.snapshot_id = current.id;
    judgment.previous_event = Some(event);
    assert!(repo.record_judgment("case", &judgment).is_err());
    judgment.decision = JudgmentDecision::Dismiss;
    repo.record_judgment("case", &judgment).unwrap();
    let current = snapshot(false);
    assert_eq!(current.review_state(&current.judgments[0]), "DISMISSED");
    member(&connection, "five", "proven");
    repo.snapshot_scope(&scope).unwrap();
    assert!(snapshot(false).judgments.is_empty());
}
