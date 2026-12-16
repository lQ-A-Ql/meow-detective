use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceRef, ExecutionEvidenceLink, LineageRelationKind,
};
use persistence_sqlite::repositories::AssertionPublication;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::HeadExpectation;
use persistence_sqlite::repositories::LineagePageRequest;
use persistence_sqlite::repositories::LineageRepoError;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

pub fn assert_mutations_rejected(
    connection: &mut persistence_sqlite::CaseWriteSession,
    root: &std::path::Path,
    member: &AssertionSemanticVersion,
) {
    let executions = {
        let repo = EvidenceLineageRepo::new(connection);
        let subject = EvidenceRef::assertion(member.identity().clone()).unwrap();
        repo.executions(
            &subject,
            &repo.snapshot(subject.case_id()).unwrap(),
            LineagePageRequest::default(),
        )
        .unwrap()
    };
    let original = &executions.items[0];
    let reference = original.verification().receipt();
    let output = persistence_source::analysis_results::read_analysis_result(
        root,
        reference.generation().source_revision(),
        reference.id(),
    )
    .unwrap();
    let mut evidence =
        SnapshotExecutionEvidence::native(&output.receipt, "derived", &output.output).unwrap();
    evidence.finish().unwrap();
    for omitted in [true, false] {
        let mut definition = member.definition().clone();
        definition.logical_key = format!("invalid-member-{omitted}");
        if omitted {
            definition.fixed_inputs.pop().unwrap();
        } else {
            definition.payload["origin"]["lv_uuid"] = "different-native-volume".into();
        }
        let changed = AssertionSemanticVersion::new(definition).unwrap();
        let result: persistence_sqlite::DbResult<()> = connection.with_immediate_tx(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            repo.publish_in_transaction(
                tx,
                &AssertionPublication {
                    version: &changed,
                    relation: LineageRelationKind::Observation,
                    head: HeadExpectation::Absent,
                    actor_id: "system",
                    projections: &[],
                },
            )
            .unwrap();
            let link = ExecutionEvidenceLink::new(
                EvidenceRef::assertion(changed.identity().clone()).unwrap(),
                original.run_id(),
                original.work_key(),
                original.attempt().clone(),
                original.verification().clone(),
            )
            .unwrap();
            assert!(matches!(
                repo.record_snapshot_execution_in_transaction(tx, &link, "system", &evidence),
                Err(LineageRepoError::Binding("native fact mapping or version"))
            ));
            Err(persistence_sqlite::DbError::System(
                "rollback invalid member fixture".into(),
            ))
        });
        assert!(result.is_err());
    }
}
