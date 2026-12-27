use super::{call, request, server};
use crate::state::AppState;
use app_services::cases as case_service;
use app_services::evidence::EvidenceService;
use domain::error::ServiceErrorCategory;
use domain::mcp::HostPolicy;
use domain::{
    evidence_io::FileRangeRequest, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use evidence_access::file_service;
use persistence_source::control::{self as source_db, GlobalFileId};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;
use transport::proto::meow::{evidence::v1 as evidence_wire, mcp::v1 as wire};

fn extraction_arguments(
    file_ref: &evidence_wire::EvidenceRef,
    destination: Option<&std::path::Path>,
    relative: Option<&str>,
) -> Value {
    transport::proto_json::to_value(
        "meow.mcp.v1.ExtractEvidenceFileRequest",
        &wire::ExtractEvidenceFileRequest {
            file_ref: Some(file_ref.clone()),
            destination_path: destination.map(|path| path.to_str().unwrap().to_owned()),
            relative_path: relative.map(str::to_owned),
            overwrite: false,
        },
    )
    .unwrap()
}

fn attach_evidence(state: &AppState, temporary: &tempfile::TempDir) -> String {
    let evidence = temporary.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("proof.txt"), b"MCP byte proof").unwrap();
    let case =
        case_service::create_case(&temporary.path().join("cases"), "HTTP File Case", None).unwrap();
    let source = DataSource {
        id: DataSourceId("mcp-http-files".into()),
        name: "evidence".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(&*case.write_session().unwrap())
        .insert_with_storage(&case.meta.id, &source, &storage)
        .unwrap();
    let mut conn = source_db::open_source_db(&case.case_root, &source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&conn)
        .upsert_source_local_metadata(&case.meta.id, &source)
        .unwrap();
    let fs = evidence_core::LogicalFsReader::open(&source.source_path, "evidence").unwrap();
    file_service::enumerate_filesystem(&conn, &source.id, &fs).unwrap();
    crate::tests::source_fixture::seal_source(
        &mut case.write_session().unwrap(),
        &mut conn,
        &source.id,
    )
    .unwrap();
    let entry = FileRepo::new(&conn)
        .find_by_data_source(&source.id)
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "proof.txt")
        .unwrap();
    let file_id = GlobalFileId::new(source.id, entry.id).encode().0;
    state.set_test_case(Some(case));
    file_id
}

#[tokio::test]
async fn http_reads_evidence_and_preserves_tool_settings_case_scope_and_audit() {
    let (state, endpoint, temporary) = server().await;
    let file_id = attach_evidence(&state, &temporary);
    let roots = call(
        &endpoint,
        "forensics.list_files",
        json!({"dataSourceId":"mcp-http-files"}),
    )
    .await;
    assert_eq!(roots["isError"], false);
    let directory = roots["structuredContent"]["rows"][0]["id"].clone();
    let children = call(
        &endpoint,
        "forensics.list_files",
        json!({"dataSourceId":"mcp-http-files","parentId":directory}),
    )
    .await;
    assert_eq!(children["structuredContent"]["rows"][0]["id"], file_id);
    let children: evidence_wire::FileRowsPage = transport::proto_json::from_value(
        "meow.evidence.v1.FileRowsPage",
        children["structuredContent"].clone(),
    )
    .unwrap();
    let file_ref = children.rows[0].evidence_ref.clone().unwrap();
    let file_ref_json =
        transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &file_ref).unwrap();
    let metadata = call(
        &endpoint,
        "forensics.get_file_metadata",
        json!({"fileRef":file_ref_json}),
    )
    .await;
    assert_eq!(metadata["isError"], false, "{metadata}");
    assert_eq!(metadata["structuredContent"]["size"], "14");
    let metadata: evidence_wire::FileEntryRow = transport::proto_json::from_value(
        "meow.evidence.v1.FileEntryRow",
        metadata["structuredContent"].clone(),
    )
    .unwrap();
    assert_eq!(metadata.size, Some(14));
    assert_eq!(metadata.evidence_ref.as_ref(), Some(&file_ref));
    let mut stale_gen = file_ref.clone();
    if let Some(evidence_wire::evidence_ref::Target::File(ref mut file)) = stale_gen.target {
        if let Some(ref mut generation) = file.generation {
            generation.generation = "stale-generation".into();
        }
    }
    let stale_meta = call(
        &endpoint,
        "forensics.get_file_metadata",
        json!({
            "fileRef": transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &stale_gen).unwrap()
        }),
    )
    .await;
    assert_eq!(stale_meta["isError"], true);
    let mut wrong_rev = file_ref.clone();
    if let Some(evidence_wire::evidence_ref::Target::File(ref mut file)) = wrong_rev.target {
        if let Some(ref mut generation) = file.generation {
            if let Some(ref mut source) = generation.source_revision {
                source.revision += 1;
            }
        }
    }
    let wrong_meta = call(
        &endpoint,
        "forensics.get_file_metadata",
        json!({
            "fileRef": transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &wrong_rev).unwrap()
        }),
    )
    .await;
    assert_eq!(wrong_meta["isError"], true);
    let read_request = wire::ReadFileRequest {
        target: Some(wire::read_file_request::Target::FileRef(file_ref.clone())),
        length: Some(4),
        encoding: Some(wire::FileEncoding::Utf8 as i32),
        ..Default::default()
    };
    let content = call(
        &endpoint,
        "forensics.read_file",
        transport::proto_json::to_value("meow.mcp.v1.ReadFileRequest", &read_request).unwrap(),
    )
    .await;
    assert_eq!(content["isError"], false);
    assert_eq!(content["structuredContent"]["text"], "MCP ");
    assert_eq!(content["structuredContent"]["bytesRead"], 4);
    let chunk: transport::proto::meow::mcp::v1::FileChunk = transport::proto_json::from_value(
        "meow.mcp.v1.FileChunk",
        content["structuredContent"].clone(),
    )
    .unwrap();
    assert!(!chunk.eof);
    assert_eq!(chunk.offset, 0);
    assert_eq!(chunk.size, 14);
    assert!(chunk.binding.is_some());
    assert_eq!(content["structuredContent"]["size"], "14");
    assert!(content["structuredContent"]["sourceRevision"]["revision"].is_string());
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 1);
    let handle_id = chunk.handle_id.clone();
    let continue_request = wire::ReadFileRequest {
        target: Some(wire::read_file_request::Target::HandleId(handle_id.clone())),
        offset: 4,
        length: Some(10),
        encoding: Some(wire::FileEncoding::Utf8 as i32),
        ..Default::default()
    };
    let continuation = call(
        &endpoint,
        "forensics.read_file",
        transport::proto_json::to_value("meow.mcp.v1.ReadFileRequest", &continue_request).unwrap(),
    )
    .await;
    assert_eq!(continuation["isError"], false);
    assert_eq!(continuation["structuredContent"]["text"], "byte proof");
    assert_eq!(continuation["structuredContent"]["handleId"], handle_id);
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 1);
    let multiple_targets = call(
        &endpoint,
        "forensics.read_file",
        json!({"fileRef":file_ref_json,"handleId":handle_id}),
    )
    .await;
    assert_eq!(multiple_targets["isError"], true);
    let missing_target = call(&endpoint, "forensics.read_file", json!({})).await;
    assert_eq!(missing_target["isError"], true);
    let unspecified_encoding = call(
        &endpoint,
        "forensics.read_file",
        json!({"handleId":handle_id,"encoding":"FILE_ENCODING_UNSPECIFIED"}),
    )
    .await;
    assert_eq!(unspecified_encoding["isError"], true);
    let closed = call(
        &endpoint,
        "forensics.close_file",
        json!({"handleId":handle_id}),
    )
    .await;
    assert_eq!(closed["isError"], false);
    assert_eq!(closed["structuredContent"]["closed"], true);
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 0);
    let closed_read = call(
        &endpoint,
        "forensics.read_file",
        json!({"handleId":handle_id}),
    )
    .await;
    assert_eq!(closed_read["isError"], true);
    assert_eq!(
        closed_read["structuredContent"]["error"]["code"],
        "EVIDENCE_SESSION_CLOSED"
    );
    let original_reference = transport::evidence_reference::file_from_proto(&file_ref).unwrap();
    let mut foreign_reference = original_reference.source().unwrap().clone();
    foreign_reference.source_id = "other-source".into();
    let foreign_reference = domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            foreign_reference,
            original_reference.generation().unwrap().generation(),
        )
        .unwrap(),
        domain::FileEntryId("file-1".into()),
    )
    .unwrap();
    let wrong_source = call(
        &endpoint,
        "forensics.read_file",
        transport::proto_json::to_value(
            "meow.mcp.v1.ReadFileRequest",
            &wire::ReadFileRequest {
                target: Some(wire::read_file_request::Target::FileRef(
                    transport::evidence_reference::to_proto(&foreign_reference).unwrap(),
                )),
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .await;
    assert_eq!(wrong_source["isError"], true);
    assert_eq!(
        wrong_source["structuredContent"]["error"]["category"],
        "validation"
    );
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 0);
    let extracted_path = temporary.path().join("desktop-extracted.txt");
    let rejected = call(
        &endpoint,
        "forensics.extract_file",
        extraction_arguments(&file_ref, Some(&extracted_path), None),
    )
    .await;
    assert_eq!(rejected["isError"], true);
    assert!(!extracted_path.exists());
    let desktop = crate::mcp_host::call_tool(
        state.clone(),
        domain::mcp::ToolCallRequest {
            name: "forensics.extract_file".into(),
            arguments: extraction_arguments(&file_ref, Some(&extracted_path), None),
        },
    )
    .await
    .unwrap();
    assert!(desktop.is_object());
    let desktop_result: evidence_wire::FileExtractionResult =
        transport::proto_json::from_value("meow.evidence.v1.FileExtractionResult", desktop)
            .unwrap();
    assert_eq!(desktop_result.file_ref.as_ref(), Some(&file_ref));
    assert_eq!(desktop_result.bytes_written, 14);
    assert_eq!(std::fs::read(&extracted_path).unwrap(), b"MCP byte proof");
    let bad = call(
        &endpoint,
        "forensics.read_file",
        json!({"fileRef":file_ref_json,"path":"C:\\private.txt"}),
    )
    .await;
    assert_eq!(bad["isError"], true);
    assert!(!bad.to_string().contains("private.txt"));
    state
        .mcp_host()
        .configure(
            state.clone(),
            HostPolicy {
                enabled: true,
                disabled_tools: ["forensics.read_file".into()].into_iter().collect(),
            },
        )
        .await
        .unwrap();
    let blocked = call(
        &endpoint,
        "forensics.read_file",
        transport::proto_json::to_value("meow.mcp.v1.ReadFileRequest", &read_request).unwrap(),
    )
    .await;
    assert_eq!(
        blocked["structuredContent"]["error"]["code"],
        "MCP_TOOL_DISABLED"
    );
    let connection = state.get_connection().unwrap();
    let events = persistence_sqlite::repositories::AuditRepo::new(connection.session())
        .query(None, Some("mcp.tool.call"), 20, 0)
        .unwrap();
    assert_eq!(events.len(), 17);
    assert!(events.iter().any(|event| event.user_id == "http"));
    assert!(events.iter().any(|event| event.user_id == "desktop"));
    assert!(events
        .iter()
        .all(|event| !event.details.contains("MCP byte proof")));
    state
        .mcp_host()
        .configure(state.clone(), HostPolicy::default())
        .await
        .unwrap();
    state.set_test_case(Some(
        case_service::create_case(&temporary.path().join("cases"), "Other Case", None).unwrap(),
    ));
    let stale = call(
        &endpoint,
        "forensics.read_file",
        transport::proto_json::to_value("meow.mcp.v1.ReadFileRequest", &read_request).unwrap(),
    )
    .await;
    assert_eq!(stale["isError"], true);
    assert_eq!(stale["structuredContent"]["error"]["category"], "security");
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 0);
    assert_eq!(
        std::fs::read(temporary.path().join("evidence/proof.txt")).unwrap(),
        b"MCP byte proof"
    );
    state.mcp_host().shutdown();
}

fn open_evidence_handle(
    state: &AppState,
    file_id: &str,
) -> (EvidenceService, domain::CaseId, String) {
    let (case_root, case_meta) = {
        let active = crate::state::require_active_case(state).unwrap();
        (active.case_root, active.meta)
    };
    let connection = persistence_sqlite::CaseReadSession::open(&case_root.join("app.db")).unwrap();
    let evidence = EvidenceService::new(
        state.preview_runtime().clone(),
        state.bitlocker_runtime().clone(),
    );
    let opened = evidence
        .open(
            &connection,
            &case_root,
            &case_meta.id,
            &evidence_access::file_service::get_file_metadata_for_case(
                &connection,
                &case_root,
                &case_meta.id,
                file_id,
            )
            .unwrap()
            .evidence_ref,
            None,
        )
        .unwrap();
    (evidence, case_meta.id, opened.info.handle_id)
}

#[tokio::test]
async fn invocation_drop_closes_unpublished_file_sessions() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let file_id = attach_evidence(&state, &temporary);
    let (evidence, case_id, handle_id) = open_evidence_handle(&state, &file_id);
    let invocation = crate::mcp_host::invocation::Invocation::new(
        &state.case_session_reader(),
        &state.mcp_host().execution_cancel,
        None,
        CancellationToken::new(),
        "forensics.read_file",
    )
    .unwrap();
    invocation
        .track_file_session(
            EvidenceService::new(
                state.preview_runtime().clone(),
                state.bitlocker_runtime().clone(),
            ),
            case_id.clone(),
            handle_id.clone(),
        )
        .unwrap();
    drop(invocation);
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 0);
    let error = evidence
        .read(
            &case_id,
            &FileRangeRequest {
                handle_id,
                offset: 0,
                length: 64,
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_SESSION_CLOSED"));
}

#[tokio::test]
async fn cancelled_invocation_cannot_publish_its_new_file_session() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let file_id = attach_evidence(&state, &temporary);
    let (evidence, case_id, handle_id) = open_evidence_handle(&state, &file_id);
    let cancel = CancellationToken::new();
    let invocation = crate::mcp_host::invocation::Invocation::new(
        &state.case_session_reader(),
        &state.mcp_host().execution_cancel,
        None,
        cancel.clone(),
        "forensics.read_file",
    )
    .unwrap();
    invocation
        .track_file_session(
            EvidenceService::new(
                state.preview_runtime().clone(),
                state.bitlocker_runtime().clone(),
            ),
            case_id.clone(),
            handle_id.clone(),
        )
        .unwrap();
    cancel.cancel();
    assert_eq!(
        invocation.publish_file_session().unwrap_err().code,
        "CANCELLED"
    );
    drop(invocation);
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 0);
    let error = evidence
        .read(
            &case_id,
            &FileRangeRequest {
                handle_id,
                offset: 0,
                length: 64,
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_SESSION_CLOSED"));
}

#[tokio::test]
async fn published_file_sessions_survive_invocation_drop_until_closed() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let file_id = attach_evidence(&state, &temporary);
    let (evidence, case_id, handle_id) = open_evidence_handle(&state, &file_id);
    let invocation = crate::mcp_host::invocation::Invocation::new(
        &state.case_session_reader(),
        &state.mcp_host().execution_cancel,
        None,
        CancellationToken::new(),
        "forensics.read_file",
    )
    .unwrap();
    invocation
        .track_file_session(
            EvidenceService::new(
                state.preview_runtime().clone(),
                state.bitlocker_runtime().clone(),
            ),
            case_id.clone(),
            handle_id.clone(),
        )
        .unwrap();
    invocation.publish_file_session().unwrap();
    drop(invocation);
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 1);
    let range = evidence
        .read(
            &case_id,
            &FileRangeRequest {
                handle_id: handle_id.clone(),
                offset: 0,
                length: 64,
            },
        )
        .unwrap();
    assert_eq!(range.range.raw_bytes, b"MCP byte proof");
    assert!(evidence.close(&case_id, &handle_id).unwrap());
    assert_eq!(state.preview_runtime().stats().unwrap().session_count, 0);
}

#[tokio::test]
async fn http_extract_uses_source_relative_paths_and_rejects_escape_and_overwrite() {
    let (state, endpoint, temporary) = server().await;
    let file_id = attach_evidence(&state, &temporary);
    let roots = call(
        &endpoint,
        "forensics.list_files",
        json!({"dataSourceId":"mcp-http-files"}),
    )
    .await;
    let directory = roots["structuredContent"]["rows"][0]["id"].clone();
    let children = call(
        &endpoint,
        "forensics.list_files",
        json!({"dataSourceId":"mcp-http-files","parentId":directory}),
    )
    .await;
    assert_eq!(children["structuredContent"]["rows"][0]["id"], file_id);
    let children: evidence_wire::FileRowsPage = transport::proto_json::from_value(
        "meow.evidence.v1.FileRowsPage",
        children["structuredContent"].clone(),
    )
    .unwrap();
    let file_ref = children.rows[0].evidence_ref.clone().unwrap();
    let arguments = extraction_arguments(&file_ref, None, Some("nested/proof.txt"));
    let extraction = call(&endpoint, "forensics.extract_file", arguments.clone()).await;
    assert_eq!(extraction["isError"], false, "{extraction}");
    let result: evidence_wire::FileExtractionResult = transport::proto_json::from_value(
        "meow.evidence.v1.FileExtractionResult",
        extraction["structuredContent"].clone(),
    )
    .unwrap();
    assert_eq!(result.file_ref.as_ref(), Some(&file_ref));
    assert_eq!(result.bytes_written, 14);
    let case_root = crate::state::require_active_case(&state).unwrap().case_root;
    let destination = case_root.join("exports/mcp/mcp-http-files/nested/proof.txt");
    assert_eq!(std::fs::read(&destination).unwrap(), b"MCP byte proof");
    assert_eq!(
        call(&endpoint, "forensics.extract_file", arguments).await["isError"],
        true
    );
    for relative in [
        "../outside.txt",
        "nested/../../outside.txt",
        "C:\\outside.txt",
        "proof.txt:stream",
    ] {
        assert_eq!(
            call(
                &endpoint,
                "forensics.extract_file",
                extraction_arguments(&file_ref, None, Some(relative))
            )
            .await["isError"],
            true
        );
    }
    let mut invalid_arguments = extraction_arguments(&file_ref, None, None);
    invalid_arguments["relativePath"] = json!(42);
    let invalid = request(&endpoint, json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"forensics.extract_file","arguments":invalid_arguments}})).await;
    let invalid: serde_json::Value = invalid.json().await.unwrap();
    assert_eq!(invalid["result"]["isError"], true);
    assert_eq!(
        invalid["result"]["structuredContent"]["error"]["category"],
        "validation"
    );
    assert!(!temporary.path().join("outside.txt").exists());
    assert_eq!(std::fs::read(&destination).unwrap(), b"MCP byte proof");
    let protected_root = case_root.join("exports/mcp/mcp-http-files/protected");
    std::fs::create_dir_all(&protected_root).unwrap();
    std::fs::write(protected_root.join("proof.txt"), b"PROTECTED EVIDENCE").unwrap();
    {
        let active = crate::state::require_active_case(&state).unwrap();
        let connection = state.get_connection().unwrap();
        let protected_source = DataSource {
            id: DataSourceId("protected-evidence".into()),
            name: "Protected evidence".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: protected_root.clone(),
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(connection.session())
            .insert_with_storage(
                &active.meta.id,
                &protected_source,
                &persistence_source::control::source_storage(
                    &protected_source.id.0,
                    Some("windows"),
                    None,
                ),
            )
            .unwrap();
    }
    let protected = call(
        &endpoint,
        "forensics.extract_file",
        extraction_arguments(&file_ref, None, Some("protected/new-directory/proof.txt")),
    )
    .await;
    assert_eq!(protected["isError"], true);
    assert!(!protected_root.join("new-directory").exists());
    assert_eq!(
        std::fs::read(protected_root.join("proof.txt")).unwrap(),
        b"PROTECTED EVIDENCE"
    );
    assert_eq!(
        std::fs::read(temporary.path().join("evidence/proof.txt")).unwrap(),
        b"MCP byte proof"
    );
    state.mcp_host().shutdown();
}
