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
        let mut subject = EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap();
        let mut input = EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap();
        match invalid {
            "stale-subject" | "stale-input" => {
                let source = if invalid == "stale-subject" {
                    &fixture.facts.source
                } else {
                    &fixture.facts.parent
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
                        .facts
                        .fact("unpublished-input", Confidence::Candidate)
                        .identity()
                        .clone(),
                )
                .unwrap();
            }
            "unadmitted-generation" => {
                subject = EvidenceRef::file(
                    GenerationRef::new(fixture.facts.source.clone(), "unadmitted-generation")
                        .unwrap(),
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
            LineageRows::AssertionVersions,
            LineageRows::AssertionHeads,
            LineageRows::AssertionHeadHistory,
            LineageRows::EvidenceRefs,
            LineageRows::SupportGroups,
            LineageRows::SupportLinks,
            LineageRows::Audit,
            LineageRows::Ledger,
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
