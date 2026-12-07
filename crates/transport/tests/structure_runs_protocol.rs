use domain::{
    structure::{RunReference, RunState},
    structure_query::{RunEvent, RunEventPayload, RunPage},
};
use prost::Message;
use transport::{
    proto::meow::structure::{
        events::v1 as events, primitives::v1 as primitive, query::v1 as query,
        selectors::v1 as selector, submission::v1 as submission, v1 as wire,
    },
    structure_runs,
};

#[test]
fn structured_submission_preserves_full_width_capture_and_file_range() {
    let request = submission::PlanRunRequest {
        client_request_key: "request".into(),
        submission: Some(submission::StructureSubmission {
            case_id: "case".into(),
            inputs: vec![submission::InputReference {
                input: Some(submission::input_reference::Input::Registered(
                    transport::proto::meow::common::v1::SourceCaptureRef {
                        source: Some(transport::proto::meow::common::v1::SourceRevisionRef {
                            case_id: "case".into(),
                            source_id: "source".into(),
                            revision: u64::MAX,
                        }),
                        acquisition_id: "capture".into(),
                    },
                )),
            }],
            targets: vec![selector::TargetSelector {
                target: Some(selector::target_selector::Target::Block(
                    selector::BlockTarget {
                        view_id: "view".into(),
                        range: Some(primitive::ByteRange {
                            start: 9_007_199_254_740_993,
                            length: 4096,
                        }),
                    },
                )),
            }],
            version_selection: Some(primitive::VersionSelection {
                selection: Some(primitive::version_selection::Selection::Current(
                    primitive::Empty {},
                )),
            }),
            goals: vec![primitive::Goal::RangeRead as i32],
            resource_policy: Some(submission::ResourcePolicy {
                bytes: u64::MAX,
                readers: 1,
                handles: 2,
                cpu: 1,
                io_domains: 1,
                priority: primitive::ReadPriority::Normal as i32,
                deadline_unix_ms: None,
                active_work_items: 32,
                page_rows: 512,
                page_bytes: 4096,
            }),
            analysis_profiles: Vec::new(),
            adapter_hints: Vec::new(),
            import_options: None,
        }),
    };
    let decoded = submission::PlanRunRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let model = structure_runs::plan_request(decoded).unwrap();
    assert_eq!(model.submission.resource_policy.bytes, u64::MAX);
    let domain::structure::StructureInputRef::Registered { capture } = &model.submission.inputs[0]
    else {
        unreachable!()
    };
    assert_eq!(capture.source.revision, u64::MAX);
    let domain::structure::TargetSelector::Block { range, .. } = &model.submission.targets[0]
    else {
        unreachable!()
    };
    assert_eq!(range.start(), 9_007_199_254_740_993);
}

#[test]
fn all_control_and_query_requests_require_case_identity_and_valid_scope() {
    assert!(structure_runs::run_request(wire::RunRequest {
        case_id: String::new(),
        run_id: "run".into()
    })
    .is_err());
    assert!(structure_runs::page_request(query::RunPageRequest {
        case_id: "case".into(),
        run_id: "run".into(),
        cursor: None,
        limit: 513,
        page_bytes: 4096,
    })
    .is_err());
    let invalid = wire::CancelRunRequest {
        case_id: "case".into(),
        run_id: "run".into(),
        scope: Some(wire::RunScope {
            scope: Some(wire::run_scope::Scope::Targets(wire::TargetScope {
                target_ids: vec!["same".into(), "same".into()],
            })),
        }),
    };
    assert!(structure_runs::cancel_request(invalid).is_err());
    assert!(structure_runs::receipt_request(
        transport::proto::meow::structure::receipts::v1::ReceiptRequest {
            case_id: "case".into(),
            run_id: "run".into(),
            attempt_id: "attempt".into(),
            receipt_id: "receipt".into(),
        }
    )
    .is_ok());
    assert!(structure_runs::input_request(
        transport::proto::meow::structure::inputs::v1::RunInputRequest {
            case_id: "case".into(),
            run_id: "run".into(),
            attempt_id: "attempt".into(),
            ticket_id: "ticket".into(),
        }
    )
    .is_ok());
}

#[test]
fn reference_and_event_pages_keep_case_attempt_and_exact_integer_identity() {
    let response = wire::RunReferenceResponse::decode(
        structure_runs::reference_response(Ok(RunReference {
            case_id: "case".into(),
            run_id: "run".into(),
            attempt_id: "attempt".into(),
            state: RunState::Partial,
        }))
        .as_slice(),
    )
    .unwrap();
    let wire::run_reference_response::Result::Value(reference) = response.result.unwrap() else {
        unreachable!()
    };
    assert_eq!(reference.case_id, "case");
    assert_eq!(reference.state, wire::RunState::Partial as i32);
    let page = RunPage {
        case_id: "case".into(),
        run_id: "run".into(),
        attempt_id: "attempt".into(),
        query_version: "query".into(),
        event_sequence: u64::MAX,
        next_cursor: None,
        entries: vec![RunEvent {
            run_id: "run".into(),
            attempt_id: "attempt".into(),
            sequence: u64::MAX,
            event: RunEventPayload::StateChanged {
                state: RunState::Succeeded,
            },
        }],
    };
    let sizing = structure_runs::event_sizing();
    let bytes = (sizing.entry_bytes)(&page.entries[0]).unwrap();
    let expected_length = (sizing.response_bytes)(&page, bytes);
    let encoded = structure_runs::events_response(Ok(page));
    assert_eq!(encoded.len(), expected_length);
    let response = events::EventPageResponse::decode(encoded.as_slice()).unwrap();
    let events::event_page_response::Result::Value(page) = response.result.unwrap() else {
        unreachable!()
    };
    assert_eq!(page.snapshot.unwrap().event_sequence, u64::MAX);
    assert_eq!(page.entries[0].sequence, u64::MAX);
}
