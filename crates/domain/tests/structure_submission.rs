use std::collections::BTreeSet;

use domain::structure::{
    AcquisitionId, InputCaptureBinding, ReadPriority, SourceCaptureRef, SourceRevisionRef,
    StructureGoal, StructureInputRef, StructureIntakeRef, StructureResourcePolicy,
    StructureSubmission, StructureSubmissionError, VersionSelection,
};

fn intake(ticket: &str, source: &str) -> StructureInputRef {
    StructureInputRef::Intake {
        intake: StructureIntakeRef {
            case_id: "case".into(),
            ticket_id: ticket.into(),
            source_id: source.into(),
            acquisition_id: AcquisitionId::new("acquisition").unwrap(),
        },
    }
}

fn capture(source: &str, revision: u64) -> SourceCaptureRef {
    SourceCaptureRef::new(
        SourceRevisionRef {
            case_id: "case".into(),
            source_id: source.into(),
            revision,
        },
        AcquisitionId::new("acquisition").unwrap(),
    )
    .unwrap()
}

fn submission() -> StructureSubmission {
    StructureSubmission {
        case_id: "case".into(),
        inputs: vec![intake("ticket-a", "source-a")],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: StructureResourcePolicy {
            bytes: 1024 * 1024,
            readers: 1,
            handles: 2,
            cpu: 1,
            io_domains: 1,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 32,
            page_rows: 512,
            page_bytes: 4096,
        },
        adapter_hints: BTreeSet::new(),
        import_options: None,
    }
}

#[test]
fn unregistered_inputs_round_trip_without_a_fabricated_capture() {
    let submission = submission();
    submission.validate().unwrap();
    let json = serde_json::to_value(&submission).unwrap();
    assert!(json["inputs"][0].get("capture").is_none());
    assert!(json["inputs"][0]["intake"].get("revision").is_none());
    let restored: StructureSubmission = serde_json::from_value(json).unwrap();
    assert_eq!(submission, restored);
    assert_eq!(submission.fingerprint().unwrap().len(), 64);
}

#[test]
fn authorized_intake_binding_preserves_the_actual_registered_revision() {
    let submission = submission();
    let capture = capture("source-a", u64::MAX);
    let request = submission
        .bind_captures(&[InputCaptureBinding {
            ticket_id: "ticket-a".into(),
            capture: capture.clone(),
        }])
        .unwrap();
    assert_eq!(request.source_scope, vec![capture]);
    assert_eq!(request.goals, submission.goals);
    request.validate().unwrap();
}

#[test]
fn missing_duplicate_foreign_or_extra_capture_bindings_are_rejected() {
    let submission = submission();
    assert!(submission.bind_captures(&[]).is_err());
    let binding = InputCaptureBinding {
        ticket_id: "ticket-a".into(),
        capture: capture("source-a", 1),
    };
    assert!(submission
        .bind_captures(&[binding.clone(), binding.clone()])
        .is_err());
    let mut foreign_source = binding.clone();
    foreign_source.capture.source.source_id = "foreign".into();
    assert!(matches!(
        submission.bind_captures(&[foreign_source]),
        Err(StructureSubmissionError::Binding)
    ));
    let mut foreign_case = binding.clone();
    foreign_case.capture.source.case_id = "another-case".into();
    assert!(submission.bind_captures(&[foreign_case]).is_err());
    let mut foreign_acquisition = binding.clone();
    foreign_acquisition.capture.acquisition_id = AcquisitionId::new("other").unwrap();
    assert!(submission.bind_captures(&[foreign_acquisition]).is_err());
    let extra = InputCaptureBinding {
        ticket_id: "not-authorized".into(),
        capture: capture("source-b", 1),
    };
    assert!(submission.bind_captures(&[binding, extra]).is_err());
}

#[test]
fn registered_inputs_retain_the_exact_capture_and_cannot_be_overridden() {
    let mut submission = submission();
    let expected = capture("registered", 19);
    submission.inputs.push(StructureInputRef::Registered {
        capture: expected.clone(),
    });
    let request = submission
        .bind_captures(&[InputCaptureBinding {
            ticket_id: "ticket-a".into(),
            capture: capture("source-a", 1),
        }])
        .unwrap();
    assert!(request.source_scope.contains(&expected));
    let restored = StructureSubmission::from_registered(&request).unwrap();
    assert_eq!(restored.bind_captures(&[]).unwrap(), request);
}

#[test]
fn input_order_and_exact_duplicates_preserve_submission_identity() {
    let mut original = submission();
    original.inputs.push(intake("ticket-b", "source-b"));
    let mut reordered = original.clone();
    reordered.inputs.reverse();
    reordered.inputs.push(original.inputs[0].clone());
    assert_eq!(original.identity().unwrap(), reordered.identity().unwrap());
    assert_eq!(
        original.fingerprint().unwrap(),
        reordered.fingerprint().unwrap()
    );
    reordered.inputs[0] = intake("replacement", "source-b");
    assert_ne!(original.identity().unwrap(), reordered.identity().unwrap());
}

#[test]
fn conflicting_sources_and_reused_ticket_authorizations_are_rejected() {
    let mut submission = submission();
    submission
        .inputs
        .push(intake("different-ticket", "source-a"));
    assert!(matches!(
        submission.validate(),
        Err(StructureSubmissionError::ConflictingInput)
    ));
    submission.inputs.pop();
    submission.inputs.push(intake("ticket-a", "source-b"));
    assert!(matches!(
        submission.validate(),
        Err(StructureSubmissionError::ConflictingInput)
    ));
}

#[test]
fn decode_rejects_invalid_scope_unknown_fields_and_invalid_intake_identifiers() {
    let original = serde_json::to_value(submission()).unwrap();
    let mut changed = original.clone();
    changed["inputs"][0]["intake"]["caseId"] = "foreign-case".into();
    assert!(serde_json::from_value::<StructureSubmission>(changed).is_err());
    let mut changed = original.clone();
    changed["inputs"][0]["intake"]["ticketId"] = " ".into();
    assert!(serde_json::from_value::<StructureSubmission>(changed).is_err());
    let mut changed = original.clone();
    changed["inputs"][0]["unexpected"] = true.into();
    assert!(serde_json::from_value::<StructureSubmission>(changed).is_err());
    let mut changed = original;
    changed["inputs"][0]["intake"]["hostPath"] = "not-a-ticket".into();
    assert!(serde_json::from_value::<StructureSubmission>(changed).is_err());
}

#[test]
fn registered_source_references_reject_unknown_fields_inside_the_capture() {
    let mut submission = submission();
    submission.inputs = vec![StructureInputRef::Registered {
        capture: capture("registered", 7),
    }];
    let original = serde_json::to_value(&submission).unwrap();
    for field in ["unknownField", "sourceID", "revisionId"] {
        let mut changed = original.clone();
        changed["inputs"][0]["capture"]["source"][field] = true.into();
        assert!(
            serde_json::from_value::<StructureSubmission>(changed).is_err(),
            "{field}"
        );
    }
}
