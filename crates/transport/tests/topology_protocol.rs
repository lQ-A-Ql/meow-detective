use domain::investigation::{
    ClusterRelation, ClusterSnapshot, JudgmentDecision, JudgmentEvent, RelationEvidence,
};
use prost::Message;
use transport::{
    infrastructure_graph::{judgment_request, snapshots_response},
    proto::meow::infrastructure::v1 as wire,
};

#[test]
fn review_binds_relation_period_evidence_and_storage_version() {
    let mut request = wire::RecordTopologyJudgmentRequest {
        case_id: "case".into(),
        judgment: Some(wire::TopologyJudgment {
            snapshot_id: "prior".into(),
            source_id: "node".into(),
            target_id: "version".into(),
            role: "consumes_storage".into(),
            decision: "reject".into(),
            actor: "examiner".into(),
            reason: "reviewed".into(),
            previous_event: Some(1),
            valid_from: Some(-1),
            valid_until: Some(0),
        }),
    };
    let (_, judgment) = judgment_request(request.clone()).unwrap();
    let result = snapshots_response(Ok(vec![ClusterSnapshot {
        sequence: 3,
        id: "current".into(),
        scope_id: "cluster".into(),
        kind: "ceph".into(),
        name: "Ceph".into(),
        current: true,
        history_count: 1,
        members: vec![],
        relations: vec![ClusterRelation {
            source_id: judgment.source_id.clone(),
            target_id: judgment.target_id.clone(),
            role: judgment.role.clone(),
            source_label: "node".into(),
            target_label: "volume".into(),
            confidence: "proven".into(),
            storage_version: Some("version".into()),
            evidence: [RelationEvidence {
                source_id: "disk".into(),
                revision: 5,
                assertion_id: "assertion".into(),
                file_id: Some("config".into()),
                version: Some("7".into()),
                observed_at: Some(-1),
            }]
            .into(),
        }],
        judgments: vec![JudgmentEvent {
            sequence: 2,
            recorded_at: "2026-12-30T10:00:00Z".into(),
            judgment,
        }],
    }]));
    let response = wire::ListClusterScopesResponse::decode(result.as_slice()).unwrap();
    let Some(wire::list_cluster_scopes_response::Result::Value(page)) = response.result else {
        panic!("expected snapshot");
    };
    let snapshot = &page.snapshots[0];
    assert_eq!(snapshot.judgments[0].review_state, "JUDGMENT_CONFLICT");
    assert_eq!(snapshot.judgments[0].judgment, request.judgment);
    let edge = &snapshot.relations[0];
    assert_eq!(edge.storage_version.as_deref(), Some("version"));
    assert_eq!(edge.evidence[0].observed_at, Some(-1));
    request.judgment.as_mut().unwrap().decision = "dismiss".into();
    assert_eq!(
        judgment_request(request.clone()).unwrap().1.decision,
        JudgmentDecision::Dismiss
    );
    request.judgment.as_mut().unwrap().valid_from = Some(0);
    assert!(judgment_request(request.clone()).is_err());
    request.judgment.as_mut().unwrap().valid_from = None;
    request.judgment.as_mut().unwrap().target_id.clear();
    assert!(judgment_request(request).is_err());
}
