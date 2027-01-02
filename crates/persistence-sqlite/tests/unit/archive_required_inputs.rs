use super::*;
use crate::repositories::{AssertionPublication, HeadExpectation, SourceRevisionRepo};
use crate::test_fixtures::{insert_case, insert_source};
use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceScope,
        LineageRelationKind, SupportGroup, SupportMember, SupportSemantics,
    },
    structure::{AcquisitionId, SourceRevisionContent},
};

fn version(id: usize, subject: &EvidenceRef, parent: &EvidenceRef) -> AssertionSemanticVersion {
    let scope = EvidenceScope::subject();
    let member = SupportMember::new(parent.clone(), "metadata-input", scope.clone(), None).unwrap();
    let support =
        SupportGroup::new(scope.clone(), SupportSemantics::AllRequired, vec![member]).unwrap();
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: "case".into(),
        logical_key: format!("version-{id}"),
        subject: subject.clone(),
        predicate: "contains".into(),
        scope,
        native_versions: Vec::new(),
        fixed_inputs: vec![parent.clone()],
        support_groups: vec![support],
        confidence: Confidence::Candidate,
        assessment_rule: "registered-metadata-v1".into(),
        parser_id: "source-revision-metadata".into(),
        parser_version: "1".into(),
        policy_version: "metadata-analysis/1".into(),
        payload: serde_json::json!({"observation": id}),
    })
    .unwrap()
}

#[test]
fn archive_batches_check_current_versions_required_links_and_unpublished_inputs() {
    let db = crate::CaseWriteSession::open_in_memory().unwrap();
    db.run_migrations().unwrap();
    insert_case(&db, "case", "Archive").unwrap();
    let revisions = SourceRevisionRepo::new(&db);
    let source = |id: &str| {
        insert_source(&db, "case", id, id, "raw", id).unwrap();
        revisions
            .bind(
                "case",
                id,
                &SourceRevisionContent::captured(
                    AcquisitionId(id.to_owned()),
                    4096,
                    None,
                    "a".repeat(64),
                ),
                false,
            )
            .unwrap()
    };
    let derived = source("derived");
    let physical = source("physical");
    revisions
        .bind_inputs("case", "derived", std::slice::from_ref(&physical))
        .unwrap();
    let subject = EvidenceRef::source_revision(derived).unwrap();
    let parent = EvidenceRef::source_revision(physical).unwrap();
    let repo = EvidenceLineageRepo::new(&db);
    let mut outputs = Vec::new();
    for id in 0..=OUTPUT_QUERY_SUBJECTS {
        let version = version(id, &subject, &parent);
        if id == 0 {
            repo.publish(&AssertionPublication {
                version: &version,
                relation: LineageRelationKind::ContentDependency,
                head: HeadExpectation::Absent,
                actor_id: "system",
                projections: &[],
            })
            .unwrap();
        }
        outputs.push(ArchivedOutputAssertion {
            assertion: EvidenceRef::assertion(version.identity().clone()).unwrap(),
            subject: subject.clone(),
            fixed_inputs: vec![parent.clone()],
            relation: LineageRelationKind::ContentDependency,
            ledger_sequence: 1,
        });
    }
    let record = ArchiveRegistrationInput {
        execution_subject: &outputs[0].assertion,
        subject: &subject,
        fixed_inputs: &[],
        historical_parents: &[],
        historical_outputs: Some(&outputs),
    };
    let mut batch = super::super::register_support::registration_batch(
        repo.conn,
        "case",
        &[subject.canonical_id_str()],
    )
    .unwrap();
    let mut stats = QueryStats::default();
    let mut visited = 0;
    batch
        .visit_assertions(&repo, "case", &[record], &mut stats, |current, row| {
            let historical = row.historical_outputs.unwrap();
            for (_, children) in current.assertions.resolve(historical)? {
                assert_eq!(children, vec![subject.clone(), parent.clone()]);
                visited += 1;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(visited, outputs.len());
    assert_eq!((stats.version_queries, stats.input_queries), (2, 2));
    assert_eq!((stats.version_hits, stats.input_hits), (1, 1));
}
