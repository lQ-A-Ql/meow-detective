use transport::{
    dto::{StructureRunSignalDto, StructureRunSignalScopeDto},
    events::EventTopic,
};

#[test]
fn run_activity_and_target_signals_preserve_exact_persisted_sequences() {
    for scope in [
        StructureRunSignalScopeDto::Run,
        StructureRunSignalScopeDto::Activity {
            work_key: "work-1".into(),
            subject_id: "source-subject-1".into(),
            target_id: None,
        },
        StructureRunSignalScopeDto::Activity {
            work_key: "work-2".into(),
            subject_id: "target-1".into(),
            target_id: Some("target-1".into()),
        },
        StructureRunSignalScopeDto::Target {
            target_id: "target-1".into(),
        },
    ] {
        let signal = StructureRunSignalDto {
            case_id: "case".into(),
            run_id: "run".into(),
            attempt_id: "attempt".into(),
            attempt_number: 2,
            sequence: u64::MAX.to_string(),
            scope,
        };
        signal.validate().unwrap();
        let json = serde_json::to_string(&signal).unwrap();
        assert_eq!(
            serde_json::from_str::<StructureRunSignalDto>(&json).unwrap(),
            signal
        );
        assert!(json.contains("\"sequence\":\"18446744073709551615\""));
    }
    assert_eq!(
        EventTopic::StructureRunChanged.as_str(),
        "structure-run-changed"
    );
}

#[test]
fn signal_rejects_zero_sequence_and_invalid_activity_bindings() {
    let signal = r#"{"caseId":"case","runId":"run","attemptId":"attempt","attemptNumber":1,"sequence":"0","scope":{"kind":"run"}}"#;
    assert!(serde_json::from_str::<StructureRunSignalDto>(signal).is_err());
    let wrong = r#"{"caseId":"case","runId":"run","attemptId":"attempt","attemptNumber":1,"sequence":"1","scope":{"kind":"activity","workKey":"","subjectId":"subject"}}"#;
    assert!(serde_json::from_str::<StructureRunSignalDto>(wrong).is_err());
}
