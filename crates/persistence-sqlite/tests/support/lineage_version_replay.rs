use super::*;

#[test]
fn reordered_payload_keys_replay_one_complete_canonical_version_without_new_ledger_entries() {
    let fixture = Fixture::new();
    let template = fixture.fact("ordered-payload", Confidence::Candidate);
    let original_payload = payload(false);
    let reordered_payload = payload(true);
    assert_ne!(
        serde_json::to_string(&original_payload).unwrap(),
        serde_json::to_string(&reordered_payload).unwrap()
    );
    let version = with_payload(&template, original_payload);
    let reordered = with_payload(&template, reordered_payload);
    assert_eq!(version, reordered);
    assert_eq!(version.identity(), reordered.identity());
    let body = serde_json::to_string(&version).unwrap();
    assert_eq!(body, serde_json::to_string(&reordered).unwrap());
    let mut record = serde_json::to_value(&version).unwrap();
    record["definition"]["payload"] = payload(true);
    let restored: AssertionSemanticVersion = serde_json::from_value(record).unwrap();
    assert_eq!(body, serde_json::to_string(&restored).unwrap());
    let published = fixture.publish(&version);
    let before = counts(&fixture);
    let replay = fixture.publish(&reordered);
    assert!(!replay.created);
    assert!(!replay.head_changed);
    assert_eq!(replay.ledger_sequence, published.ledger_sequence);
    assert_eq!(counts(&fixture), before);
    assert_eq!(stored(&fixture, &version).0, body);
    let stored_subject: String = fixture
        .connection
        .query_row(
            "SELECT json_extract(version_json,'$.definition.subject')
             FROM provenance_assertion_versions WHERE case_id=?1 AND version_id=?2",
            params![
                version.identity().case_id(),
                version.identity().version_id()
            ],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        stored_subject,
        serde_json::to_string(&version.definition().subject).unwrap()
    );
    let reopened = open_existing(&fixture.directory.path().join("app.db")).unwrap();
    assert_eq!(
        EvidenceLineageRepo::new(&reopened)
            .version(
                version.identity().case_id(),
                version.identity().version_id()
            )
            .unwrap()
            .unwrap()
            .version,
        version
    );
    assert!(
        LedgerRepo::new(&reopened)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn repeated_publication_rejects_changed_stored_body_and_relation_without_new_ledger_entries() {
    for corruption in ["body", "relation"] {
        let fixture = Fixture::new();
        let version = fixture.fact("stored-version-integrity", Confidence::Candidate);
        fixture.publish(&version);
        let before = counts(&fixture);
        fixture
            .connection
            .execute_batch("DROP TRIGGER provenance_assertion_versions_no_update")
            .unwrap();
        let update = if corruption == "body" {
            "UPDATE provenance_assertion_versions
             SET version_json=json_set(version_json,'$.definition.payload.observation','changed')
             WHERE case_id=?1 AND version_id=?2"
        } else {
            "UPDATE provenance_assertion_versions SET relation_kind='observation'
             WHERE case_id=?1 AND version_id=?2"
        };
        assert_eq!(
            fixture
                .connection
                .execute(
                    update,
                    params![
                        version.identity().case_id(),
                        version.identity().version_id()
                    ],
                )
                .unwrap(),
            1
        );
        let changed = stored(&fixture, &version);
        assert!(matches!(
            fixture.repo().publish(&publication(
                &version,
                LineageRelationKind::ContentDependency,
                HeadExpectation::Preserve,
            )),
            Err(LineageRepoError::Conflict("assertion version"))
        ));
        assert_eq!(counts(&fixture), before);
        assert_eq!(stored(&fixture, &version), changed);
        if corruption == "body" {
            assert!(fixture
                .repo()
                .version(
                    version.identity().case_id(),
                    version.identity().version_id()
                )
                .is_err());
        }
    }
}

#[test]
fn repeated_publication_rejects_a_different_relation_and_preserves_the_original_body() {
    let fixture = Fixture::new();
    let version = fixture.fact("relation-replay", Confidence::Candidate);
    fixture.publish(&version);
    let before = counts(&fixture);
    let original = stored(&fixture, &version);
    assert!(matches!(
        fixture.repo().publish(&publication(
            &version,
            LineageRelationKind::Observation,
            HeadExpectation::Preserve,
        )),
        Err(LineageRepoError::Conflict("assertion version"))
    ));
    assert_eq!(counts(&fixture), before);
    assert_eq!(stored(&fixture, &version), original);
}

fn with_payload(
    template: &AssertionSemanticVersion,
    payload: serde_json::Value,
) -> AssertionSemanticVersion {
    let mut definition = template.definition().clone();
    definition.payload = payload;
    AssertionSemanticVersion::new(definition).unwrap()
}

fn payload(reversed: bool) -> serde_json::Value {
    let mut nested = serde_json::Map::new();
    for key in if reversed {
        ["second", "first"]
    } else {
        ["first", "second"]
    } {
        nested.insert(key.into(), json!(key));
    }
    let mut value = serde_json::Map::new();
    for (key, entry) in if reversed {
        [
            ("zeta", json!([serde_json::Value::Object(nested)])),
            ("alpha", json!(7)),
        ]
    } else {
        [
            ("alpha", json!(7)),
            ("zeta", json!([serde_json::Value::Object(nested)])),
        ]
    } {
        value.insert(key.into(), entry);
    }
    serde_json::Value::Object(value)
}

fn stored(fixture: &Fixture, version: &AssertionSemanticVersion) -> (String, String, u64) {
    fixture
        .connection
        .query_row(
            "SELECT version_json,relation_kind,ledger_sequence FROM provenance_assertion_versions
             WHERE case_id=?1 AND version_id=?2",
            params![
                version.identity().case_id(),
                version.identity().version_id()
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

fn counts(fixture: &Fixture) -> (u64, u64) {
    (
        count(&fixture.connection, "provenance_assertion_versions"),
        count(&fixture.connection, "forensic_ledger"),
    )
}
