#[path = "support/mcp_files.rs"]
mod support;

#[path = "mcp_host_files/session.rs"]
mod session;

use app_services::cases as case_service;
use evidence_access::file_service;
use mcp_adapter::{McpFileContent, McpFileReadEncoding, McpFileReadTarget, McpHostServiceError};
use serde_json::json;
use sha2::{Digest, Sha256};
use support::Fixture;

#[test]
fn file_listing_pages_roots_and_children_and_preserves_scoped_metadata() {
    let fixture = Fixture::new();
    let root = fixture
        .call("forensics.list_files", json!({"dataSourceId":"mcp-files"}))
        .unwrap();
    assert_eq!(root["rows"][0]["id"], fixture.id("evidence"));
    assert_eq!(root["totalCount"], "1");
    let mut names = Vec::new();
    for offset in 0..5 {
        let page = fixture.call("forensics.list_files", json!({"dataSourceId":"mcp-files", "parentId":fixture.id("evidence"), "limit":1, "offset":offset})).unwrap();
        assert_eq!(page["totalCount"], "5");
        assert_eq!(page["truncated"].as_bool().unwrap_or(false), offset < 4);
        let row = &page["rows"][0];
        assert_eq!(row["parentId"], fixture.id("evidence"));
        let metadata = fixture
            .call(
                "forensics.get_file_metadata",
                json!({"fileRef":row["evidenceRef"]}),
            )
            .unwrap();
        assert_eq!(metadata, *row);
        assert!(!metadata
            .to_string()
            .contains(&fixture.temporary.path().display().to_string()));
        names.push(row["name"].as_str().unwrap().to_string());
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5);
    let nested = fixture
        .call(
            "forensics.list_files",
            json!({"dataSourceId":"mcp-files", "parentId":fixture.id("nested")}),
        )
        .unwrap();
    assert_eq!(nested["rows"][0]["name"], "detail.txt");
    let past = fixture
        .call(
            "forensics.list_files",
            json!({"dataSourceId":"mcp-files", "parentId":fixture.id("evidence"), "offset":99}),
        )
        .unwrap();
    assert!(past["rows"].as_array().is_none_or(Vec::is_empty));
    assert_ne!(past["truncated"], true);
    assert!(fixture
        .call(
            "forensics.list_files",
            json!({"dataSourceId":"mcp-files", "parentId":fixture.id("text.txt")})
        )
        .is_err());
    assert!(fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("nested")),
            0,
            65_536,
            McpFileReadEncoding::Auto,
        )
        .is_err());
}

#[test]
fn real_reader_reassembles_binary_chunks_and_returns_exact_text_and_hashes() {
    let fixture = Fixture::new();
    let before = std::fs::read(fixture.temporary.path().join("evidence/binary.bin")).unwrap();
    let mut offset = 0;
    let mut handle_id = String::new();
    let mut recovered = Vec::new();
    loop {
        let chunk = fixture
            .read_file(
                if offset == 0 {
                    McpFileReadTarget::FileRef(fixture.file_reference("binary.bin"))
                } else {
                    McpFileReadTarget::HandleId(handle_id.clone())
                },
                offset,
                65_536,
                McpFileReadEncoding::Auto,
            )
            .unwrap();
        handle_id = chunk.handle_id.clone();
        let McpFileContent::Bytes(bytes) = chunk.content else {
            panic!("binary evidence must be returned as bytes")
        };
        assert!(bytes.len() <= 65_536);
        assert_eq!(chunk.bytes_read as usize, bytes.len());
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(chunk.chunk_sha256, digest);
        recovered.extend(bytes);
        offset = chunk.next_offset;
        if chunk.eof {
            break;
        }
    }
    assert!(fixture.close_file(&handle_id).unwrap());
    assert_eq!(recovered, fixture.binary);
    assert_eq!(offset, fixture.binary.len() as u64);
    assert_eq!(
        before,
        std::fs::read(fixture.temporary.path().join("evidence/binary.bin")).unwrap()
    );
    let text = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            65_536,
            McpFileReadEncoding::Auto,
        )
        .unwrap();
    assert!(
        matches!(&text.content, McpFileContent::Text(value) if value == "证据内容\nHello MCP\n")
    );
    assert!(text.eof);
    assert!(fixture.close_file(&text.handle_id).unwrap());
    let explicit = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            13,
            5,
            McpFileReadEncoding::Utf8,
        )
        .unwrap();
    assert!(matches!(&explicit.content, McpFileContent::Text(value) if value == "Hello"));
    assert!(fixture.close_file(&explicit.handle_id).unwrap());
    let encoded = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            65_536,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    assert!(
        matches!(&encoded.content, McpFileContent::Bytes(value) if value == "证据内容\nHello MCP\n".as_bytes())
    );
    assert!(fixture.close_file(&encoded.handle_id).unwrap());
}

#[test]
fn eof_empty_files_and_split_utf8_have_lossless_behavior_and_no_leaked_handles() {
    let fixture = Fixture::new();
    for (name, offset) in [
        ("empty.txt", 0),
        ("binary.bin", fixture.binary.len() as u64),
    ] {
        let result = fixture
            .read_file(
                McpFileReadTarget::FileRef(fixture.file_reference(name)),
                offset,
                65_536,
                McpFileReadEncoding::Auto,
            )
            .unwrap();
        assert_eq!(result.bytes_read, 0);
        assert!(matches!(&result.content, McpFileContent::Text(value) if value.is_empty()));
        assert!(result.eof);
        assert_eq!(result.next_offset, offset);
        assert!(fixture.close_file(&result.handle_id).unwrap());
    }
    let beyond = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            fixture.binary.len() as u64 + 1,
            65_536,
            McpFileReadEncoding::Auto,
        )
        .unwrap();
    assert!(beyond.eof);
    assert_eq!(beyond.bytes_read, 0);
    assert_eq!(beyond.next_offset, fixture.binary.len() as u64 + 1);
    assert!(fixture.close_file(&beyond.handle_id).unwrap());
    assert!(matches!(
        fixture.read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            2,
            McpFileReadEncoding::Utf8,
        ),
        Err(McpHostServiceError::InvalidUtf8)
    ));
    let split = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            2,
            McpFileReadEncoding::Auto,
        )
        .unwrap();
    assert!(
        matches!(&split.content, McpFileContent::Bytes(value) if value == &"证据内容".as_bytes()[..2])
    );
    assert!(fixture.close_file(&split.handle_id).unwrap());
    std::fs::write(fixture.temporary.path().join("evidence/text.txt"), b"short").unwrap();
    assert!(matches!(
        fixture.read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            65_536,
            McpFileReadEncoding::Auto,
        ),
        Err(McpHostServiceError::IncompleteRead)
    ));
    std::fs::remove_file(fixture.temporary.path().join("evidence/text.txt")).unwrap();
    assert!(fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            65_536,
            McpFileReadEncoding::Auto,
        )
        .is_err());
}

#[test]
fn extract_file_writes_only_to_an_external_absolute_path_and_audits_the_result() {
    let fixture = Fixture::new();
    let destination = fixture.temporary.path().join("mcp-extracted.txt");
    let result = fixture
        .call(
            "forensics.extract_file",
            json!({
                "fileRef":fixture.file_reference_json("text.txt"),
                "destinationPath":destination
            }),
        )
        .unwrap();

    assert_eq!(result["bytesWritten"], "23");
    assert_eq!(result["sizeVerified"], true);
    assert_eq!(result["auditPersisted"], true);
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        "证据内容\nHello MCP\n".as_bytes()
    );
    assert_eq!(
        std::fs::read(fixture.temporary.path().join("evidence/text.txt")).unwrap(),
        "证据内容\nHello MCP\n".as_bytes()
    );
    let error = fixture
        .call(
            "forensics.extract_file",
            json!({
                "fileRef":fixture.file_reference_json("text.txt"),
                "destinationPath":destination
            }),
        )
        .unwrap_err();
    let error = transport::CommandError::from_typed_service_error(error);
    assert_eq!(error.code, "EXPORT_DESTINATION_EXISTS");
    assert!(error.message.contains("already exists"));
    fixture
        .call(
            "forensics.extract_file",
            json!({
                "fileRef":fixture.file_reference_json("text.txt"),
                "destinationPath":destination,
                "overwrite":true
            }),
        )
        .unwrap();
    let conn = fixture.case.write_session().unwrap();
    let audit_count = persistence_sqlite::repositories::AuditRepo::new(&*conn)
        .count_by_action("file.extract")
        .unwrap();
    assert_eq!(audit_count, 3);
}

#[test]
fn input_limits_host_paths_and_case_source_ownership_are_enforced() {
    let fixture = Fixture::new();
    for length in [0, 65_537] {
        assert!(matches!(
            fixture.read_file(
                McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
                0,
                length,
                McpFileReadEncoding::Auto,
            ),
            Err(McpHostServiceError::Invalid(_))
        ));
    }
    let beyond = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            9_007_199_254_740_992,
            1,
            McpFileReadEncoding::Auto,
        )
        .unwrap();
    assert!(beyond.eof);
    assert_eq!(beyond.bytes_read, 0);
    assert_eq!(beyond.offset, 9_007_199_254_740_992);
    assert_eq!(beyond.next_offset, beyond.offset);
    assert!(fixture.close_file(&beyond.handle_id).unwrap());
    for extra in [
        json!({"limit":0}),
        json!({"limit":201}),
        json!({"offset":-1}),
    ] {
        let mut args = json!({"dataSourceId":"mcp-files"});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(fixture.call("forensics.list_files", args).is_err());
    }
    assert_eq!(
        fixture
            .call(
                "forensics.list_files",
                json!({"dataSourceId":"mcp-files", "parentId":null})
            )
            .unwrap(),
        fixture
            .call("forensics.list_files", json!({"dataSourceId":"mcp-files"}))
            .unwrap(),
    );
    for id in ["text.txt", "C:\\private.txt", "ds:outside-case:missing"] {
        let current = fixture.file_reference("text.txt");
        let reference = domain::evidence_lineage::EvidenceRef::file(
            current.generation().unwrap().clone(),
            domain::FileEntryId(id.to_owned()),
        )
        .unwrap();
        let proto_ref = transport::evidence_reference::to_proto(&reference).unwrap();
        let ref_json =
            transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &proto_ref).unwrap();
        assert!(fixture
            .call("forensics.get_file_metadata", json!({"fileRef":ref_json}))
            .is_err());
        assert!(fixture
            .read_file(
                McpFileReadTarget::FileRef(reference),
                0,
                65_536,
                McpFileReadEncoding::Auto,
            )
            .is_err());
    }
    let current = fixture.file_reference("text.txt");
    let stale_generation = domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            current.source().unwrap().clone(),
            "stale-generation",
        )
        .unwrap(),
        domain::FileEntryId(current.local_id().unwrap().to_owned()),
    )
    .unwrap();
    let stale_proto = transport::evidence_reference::to_proto(&stale_generation).unwrap();
    let stale_json =
        transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &stale_proto).unwrap();
    assert!(fixture
        .call("forensics.get_file_metadata", json!({"fileRef":stale_json}))
        .is_err());
    let wrong_revision = domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: current.case_id().to_owned(),
                source_id: current.source().unwrap().source_id.clone(),
                revision: current.source().unwrap().revision + 1,
            },
            current.generation().unwrap().generation(),
        )
        .unwrap(),
        domain::FileEntryId(current.local_id().unwrap().to_owned()),
    )
    .unwrap();
    let wrong_proto = transport::evidence_reference::to_proto(&wrong_revision).unwrap();
    let wrong_json =
        transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &wrong_proto).unwrap();
    assert!(fixture
        .call("forensics.get_file_metadata", json!({"fileRef":wrong_json}))
        .is_err());
    assert!(fixture
        .call(
            "forensics.list_files",
            json!({"dataSourceId":"outside-case", "parentId":fixture.id("evidence")})
        )
        .is_err());
    let second =
        case_service::create_case(&fixture.temporary.path().join("cases"), "Other Case", None)
            .unwrap();
    assert!(file_service::get_file_metadata_for_case(
        &*second.write_session().unwrap(),
        &second.case_root,
        &second.meta.id,
        fixture.id("text.txt")
    )
    .is_err());
}
