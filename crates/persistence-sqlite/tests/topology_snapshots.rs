use domain::{
    investigation::{JudgmentDecision, TopologyJudgment},
    structure::{AcquisitionId, SourceRevisionContent},
};
use persistence_sqlite::{
    repositories::{
        LedgerRepo, LinuxTopologyMembershipRecord, LinuxTopologyMembershipRepo,
        LinuxTopologyScopeRecord, SourceRevisionRepo, TopologyProjectionRepo,
    },
    test_fixtures::{delete_source_record, insert_case, insert_source},
    CaseWriteSession,
};

fn member(connection: &CaseWriteSession, id: &str, confidence: &str) {
    insert_source(connection, "case", id, id, "raw", &format!("{id}.raw")).unwrap();
    let revision = SourceRevisionRepo::new(connection)
        .bind(
            "case",
            id,
            &SourceRevisionContent::observed(AcquisitionId(id.into()), 4096, None),
            true,
        )
        .unwrap();
    LinuxTopologyMembershipRepo::new(connection)
        .insert(&LinuxTopologyMembershipRecord {
            scope_id: "ceph-cluster".into(),
            data_source_id: id.into(),
            role: "storage_node".into(),
            member_index: None,
            confidence: confidence.into(),
            provenance_json: serde_json::json!({
                "projection": "native-source-topology",
                "sourceRevision": revision,
                "assertionVersionId": domain::structure::canonical_identity("inventory", &revision).unwrap()
            })
            .to_string(),
        })
        .unwrap();
}

#[test]
fn snapshot_review_is_case_scoped_versioned_and_audited() {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Case").unwrap();
    let scope = LinuxTopologyScopeRecord {
        id: "ceph-cluster".into(),
        case_id: "case".into(),
        scope_kind: "ceph".into(),
        name: "Ceph".into(),
        identity_state: "candidate".into(),
        identity_fingerprint: None,
        status: "partial".into(),
        evidence_completeness: "partial".into(),
        diagnostics_json: "[]".into(),
    };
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
