use domain::{CaseId, CaseMeta};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::InvestigationStep;
use persistence_sqlite::repositories::NotebookRepo;
use persistence_sqlite::repositories::StepFilters;
use persistence_sqlite::CaseWriteSession;
use prost::Message;
use tauri::ipc::InvokeBody;
use transport::proto::meow::notebook::v1 as wire;
use transport::proto::meow::notebook::{citations::v1 as citations, steps::v1 as steps};

fn connection() -> CaseWriteSession {
    initialize(CaseWriteSession::open_in_memory().unwrap())
}

fn initialize(connection: CaseWriteSession) -> CaseWriteSession {
    connection.run_migrations().unwrap();
    CaseRepo::new(&connection)
        .create(&CaseMeta {
            id: CaseId("case-1".into()),
            name: "Notebook protocol".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    connection
}

#[test]
fn notebook_binary_adapter_preserves_service_entry_and_explicit_empty_update() {
    let mut connection = connection();
    let request = wire::CreateEntryRequest {
        case_id: "case-1".into(),
        author: "examiner".into(),
        entry_type: wire::EntryType::Finding as i32,
        title: "Evidence observation".into(),
        body_markdown: "Observed content".into(),
        tags: vec!["finding".into()],
        status: wire::EntryStatus::Draft as i32,
        parent_id: None,
    };
    let input = crate::commands::protobuf::decode_body::<wire::CreateEntryRequest>(
        &InvokeBody::Raw(request.encode_to_vec()),
    )
    .unwrap();
    let entry = app_services::notebook_service::create_entry(
        &connection,
        "case-1",
        &input.author,
        &super::entry_type(input.entry_type).unwrap(),
        &input.title,
        &input.body_markdown,
        &input.tags,
        &super::status(input.status).unwrap(),
        None,
    )
    .unwrap();
    let response =
        wire::EntryResponse::decode(super::entry_response(Ok(entry.clone())).as_slice()).unwrap();
    let Some(wire::entry_response::Result::Value(value)) = response.result else {
        panic!("the created entry must be returned");
    };
    assert_eq!(value.id, entry.id);
    assert_eq!(value.case_id, "case-1");
    assert_eq!(value.entry_type, wire::EntryType::Finding as i32);
    assert_eq!(value.tags, ["finding"]);
    assert_eq!(value.parent_id, None);

    let update = wire::UpdateEntryRequest {
        case_id: "case-1".into(),
        entry_id: value.id,
        title: None,
        body_markdown: Some(String::new()),
        tags: Some(wire::StringList { values: Vec::new() }),
        status: None,
    };
    let update = crate::commands::protobuf::decode_body::<wire::UpdateEntryRequest>(
        &InvokeBody::Raw(update.encode_to_vec()),
    )
    .unwrap();
    let updated = app_services::notebook_service::update_entry(
        &connection,
        "case-1",
        &update.entry_id,
        update.title.as_deref(),
        update.body_markdown.as_deref(),
        update.tags.as_ref().map(|tags| tags.values.as_slice()),
        None,
    )
    .unwrap();
    assert_eq!(updated.title, entry.title);
    assert!(updated.body_markdown.is_empty());
    assert!(updated.tags.is_empty());
    assert_eq!(updated.status, entry.status);

    let citation = app_services::notebook_service::add_citation(
        &mut connection,
        std::path::Path::new("."),
        "case-1",
        &entry.id,
        domain::notebook::CitationTarget::NotebookEntry(entry.id.clone()),
        "Record",
        Some(""),
    )
    .unwrap();
    let response =
        citations::CitationResponse::decode(super::citation_response(Ok(citation)).as_slice())
            .unwrap();
    let Some(citations::citation_response::Result::Value(citation)) = response.result else {
        panic!("the stored citation must be returned");
    };
    assert!(
        matches!(citation.target.unwrap().value, Some(citations::citation_target::Value::NotebookEntryId(id)) if id == entry.id)
    );
    assert_eq!(citation.snippet, Some(String::new()));
}

#[test]
fn notebook_steps_preserve_database_presence_and_full_duration() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("app.db");
    let connection = initialize(CaseWriteSession::open_or_create(&path).unwrap());
    let repository = NotebookRepo::new(&connection);
    for (id, duration_ms, success) in [
        ("pending", None, None),
        ("complete", Some(i64::MAX), Some(false)),
    ] {
        repository
            .record_step(&InvestigationStep {
                id: id.into(),
                case_id: "case-1".into(),
                step_kind: "analysis".into(),
                params_json: "{}".into(),
                timestamp: "2026-12-07T00:00:00Z".into(),
                duration_ms,
                case_state_hash: None,
                success,
                error_code: None,
            })
            .unwrap();
    }
    let mut reader = persistence_sqlite::CaseReadSession::open(&path).unwrap();
    let steps = app_services::notebook_service::list_steps(
        &mut reader,
        "case-1",
        &StepFilters::default(),
        None,
    )
    .map_err(transport::CommandError::from_typed_service_error);
    let decoded = steps::StepListResponse::decode(super::steps_response(steps).as_slice()).unwrap();
    let Some(steps::step_list_response::Result::Value(value)) = decoded.result else {
        panic!("the actual database steps must be returned");
    };
    let pending = value
        .steps
        .iter()
        .find(|step| step.id == "pending")
        .unwrap();
    assert_eq!(pending.duration_ms, None);
    assert_eq!(pending.success, None);
    let complete = value
        .steps
        .iter()
        .find(|step| step.id == "complete")
        .unwrap();
    assert_eq!(complete.duration_ms, Some(i64::MAX as u64));
    assert_eq!(complete.success, Some(false));
    assert!(super::steps::step(InvestigationStep {
        id: "invalid".into(),
        case_id: "case-1".into(),
        step_kind: "analysis".into(),
        params_json: "{}".into(),
        timestamp: String::new(),
        duration_ms: Some(-1),
        case_state_hash: None,
        success: Some(true),
        error_code: None,
    })
    .is_err());
}

#[test]
fn notebook_adapter_rejects_invalid_enums_and_json_requests() {
    for value in [0, -1, 999] {
        assert!(super::entry_type(value).is_err());
        assert!(super::status(value).is_err());
    }
    let error = crate::commands::protobuf::decode_body::<wire::CreateEntryRequest>(
        &InvokeBody::Json(serde_json::json!({"title": "legacy"})),
    )
    .unwrap_err();
    let response =
        wire::EntryResponse::decode(super::entry_response(Err(error)).as_slice()).unwrap();
    let Some(wire::entry_response::Result::Error(error)) = response.result else {
        panic!("a nonbinary request must return a protocol error");
    };
    assert_eq!(error.code, "INVALID_INPUT");
    assert!(super::citation_target(None).is_err());
}
