use super::*;

#[test]
fn ordinary_publication_rejects_invalid_inputs_without_changing_any_publication_table() {
    for invalid in [
        "stale-subject",
        "stale-input",
        "missing-assertion",
        "unadmitted-generation",
    ] {
        let fixture = Fixture::new();
        let mut subject = EvidenceRef::source_revision(fixture.source.clone()).unwrap();
        let mut input = EvidenceRef::source_revision(fixture.parent.clone()).unwrap();
        match invalid {
            "stale-subject" | "stale-input" => {
                let source = if invalid == "stale-subject" {
                    &fixture.source
                } else {
                    &fixture.parent
                };
                SourceRevisionRepo::new(&fixture.connection)
                    .bind(
                        &source.case_id,
                        &source.source_id,
                        &content(b"new capture"),
                        true,
                    )
                    .unwrap();
            }
            "missing-assertion" => {
                input = EvidenceRef::assertion(
                    fixture
                        .fact("unpublished-input", Confidence::Candidate)
                        .identity()
                        .clone(),
                )
                .unwrap();
            }
            "unadmitted-generation" => {
                subject = EvidenceRef::file(
                    GenerationRef::new(fixture.source.clone(), "unadmitted-generation").unwrap(),
                    domain::FileEntryId("unadmitted-file".into()),
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        let version = fact(
            "invalid-publication",
            subject,
            vec![input],
            Confidence::Candidate,
        );
        let tables = [
            "provenance_assertion_versions",
            "provenance_assertion_heads",
            "provenance_assertion_head_history",
            "lineage_evidence_refs",
            "evidence_support_groups",
            "evidence_support_links",
            "audit_log",
            "forensic_ledger",
        ];
        let before = tables.map(|table| count(&fixture.connection, table));
        assert!(
            fixture
                .repo()
                .publish(&publication(
                    &version,
                    LineageRelationKind::ContentDependency,
                    HeadExpectation::Absent,
                ))
                .is_err(),
            "{invalid}"
        );
        assert_eq!(
            tables.map(|table| count(&fixture.connection, table)),
            before,
            "{invalid}"
        );
    }
}
