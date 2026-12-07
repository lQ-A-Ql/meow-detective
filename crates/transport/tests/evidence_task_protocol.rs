use domain::evidence_task as model;
use prost::Message;
use transport::proto::meow::tasks::{request::v1 as request, v1 as task};

fn source() -> domain::structure::SourceRevisionRef {
    domain::structure::SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    }
}

fn file() -> domain::evidence_lineage::EvidenceRef {
    domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(source(), "catalog").unwrap(),
        domain::FileEntryId("42".into()),
    )
    .unwrap()
}

#[test]
fn all_task_request_branches_round_trip_complete_source_identity() {
    let carving = model::CarvingRequest {
        source_revision: source(),
        offset: Some(9_007_199_254_740_993),
        length: None,
    };
    let requests = [
        model::EvidenceTaskRequest::CarvePng(carving.clone()),
        model::EvidenceTaskRequest::CarveZip(carving),
        model::EvidenceTaskRequest::Digest(model::CalculateEvidenceDigestRequest {
            target: model::DigestTarget::File(file()),
            algorithm: model::DigestAlgorithm::Sha256,
            force_recompute: true,
        }),
        model::EvidenceTaskRequest::NestedImport(model::NestedImportRequest { file_ref: file() }),
        model::EvidenceTaskRequest::ContentIndex(model::ContentIndexRequest {
            source_revision: source(),
        }),
        model::EvidenceTaskRequest::RegistrySearch(model::RegistrySearchRequest {
            file_ref: file(),
            session_id: "registry-session".into(),
            query: "password".into(),
        }),
    ];
    for input in requests {
        let encoded = transport::evidence_tasks::request_to_proto(&input).unwrap();
        let decoded =
            request::EvidenceTaskRequest::decode(encoded.encode_to_vec().as_slice()).unwrap();
        let (_, actual) =
            transport::evidence_tasks::start_request(request::StartEvidenceTaskRequest {
                case_id: "case".into(),
                request: Some(decoded),
            })
            .unwrap();
        assert_eq!(actual, input);
        assert_eq!(actual.source().unwrap().revision, u64::MAX);
    }
}

#[test]
fn task_protocol_rejects_missing_and_foreign_identity() {
    assert!(
        transport::evidence_tasks::start_request(request::StartEvidenceTaskRequest::default())
            .is_err()
    );
    let input = transport::evidence_tasks::request_to_proto(
        &model::EvidenceTaskRequest::ContentIndex(model::ContentIndexRequest {
            source_revision: source(),
        }),
    )
    .unwrap();
    assert!(
        transport::evidence_tasks::start_request(request::StartEvidenceTaskRequest {
            case_id: "other".into(),
            request: Some(input)
        })
        .is_err()
    );
    assert!(
        transport::evidence_tasks::task_request(request::EvidenceTaskRequestById {
            case_id: "case".into(),
            task_id: String::new()
        })
        .is_err()
    );
}

#[test]
fn task_status_preserves_actual_binding_and_complete_integer_progress() {
    let binding = domain::structure::SourceBinding::new(
        domain::structure::SourceCaptureRef::new(
            source(),
            domain::structure::AcquisitionId("capture".into()),
        )
        .unwrap(),
        "ab".repeat(32),
        "catalog",
        vec![source()],
    )
    .unwrap();
    let bytes = transport::evidence_tasks::response(Ok(model::EvidenceTask {
        case_id: "case".into(),
        task_id: "task".into(),
        kind: model::EvidenceTaskKind::ContentIndex,
        state: model::EvidenceTaskState::Running,
        input: model::TaskInputIdentity::Source {
            binding,
            input_fingerprint: "source-fingerprint".into(),
        },
        bytes_processed: u64::MAX - 1,
        total_bytes: u64::MAX,
        result: None,
        error_code: None,
    }));
    let response = task::EvidenceTaskResponse::decode(bytes.as_slice()).unwrap();
    let Some(task::evidence_task_response::Result::Value(value)) = response.result else {
        panic!("task response required")
    };
    assert_eq!(value.total_bytes - value.bytes_processed, 1);
    let json = transport::proto_json::to_value("meow.tasks.v1.EvidenceTask", &value).unwrap();
    assert_eq!(json["totalBytes"], u64::MAX.to_string());
    let Some(transport::proto::meow::tasks::input::v1::task_input_identity::Identity::Source(
        input,
    )) = value.input.unwrap().identity
    else {
        panic!("source identity required")
    };
    assert_eq!(
        input
            .binding
            .unwrap()
            .capture
            .unwrap()
            .source
            .unwrap()
            .revision,
        u64::MAX
    );
}
