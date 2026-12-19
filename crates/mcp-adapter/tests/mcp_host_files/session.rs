use persistence_sqlite::CaseReadAccess;
use std::{io::Write, sync::Arc, time::Duration};

use crate::support::Fixture;
use analysis_core::registry_browser_service::RegistryBrowserRegistry;
use domain::error::ServiceErrorCategory;
use domain::structure::AcquisitionId;
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service::PreviewRuntimeRegistry;
use mcp_adapter::{
    close_file, read_file, McpFileContent, McpFileReadEncoding, McpFileReadRequest,
    McpFileReadTarget, McpHostFileQueryContext, McpHostQueryContext, McpHostServiceError,
    MCP_FILE_READ_MAX_BYTES,
};
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};

#[test]
fn mcp_handle_reads_keep_one_bound_session_across_four_chunks() {
    let fixture = Fixture::new();
    let mut target = McpFileReadTarget::FileRef(fixture.file_reference("binary.bin"));
    let mut offset = 0;
    let mut handle_id = None;
    let mut source_revision = None;
    let mut recovered = Vec::new();
    let mut chunks = 0;
    loop {
        let chunk = fixture
            .read_file(target, offset, 32_768, McpFileReadEncoding::Base64)
            .unwrap();
        assert_eq!(chunk.file_id, fixture.id("binary.bin"));
        assert_eq!(chunk.size, fixture.binary.len() as u64);
        assert_eq!(chunk.offset, offset);
        if let Some(handle_id) = &handle_id {
            assert_eq!(&chunk.handle_id, handle_id);
            assert!(chunk.binding.is_none());
            assert_eq!(chunk.source_revision, *source_revision.as_ref().unwrap());
        } else {
            let binding = chunk.binding.as_ref().unwrap();
            assert_eq!(binding.capture().source, chunk.source_revision);
            assert!(!binding.scope_fingerprint().is_empty());
            handle_id = Some(chunk.handle_id.clone());
            source_revision = Some(chunk.source_revision.clone());
        }
        let McpFileContent::Bytes(bytes) = chunk.content else {
            panic!("binary read must provide the actual bytes");
        };
        assert_eq!(chunk.bytes_read as usize, bytes.len());
        assert_eq!(
            bytes,
            fixture.binary[offset as usize..offset as usize + bytes.len()]
        );
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(chunk.chunk_sha256, digest);
        recovered.extend(bytes);
        offset = chunk.next_offset;
        chunks += 1;
        assert_eq!(fixture.registry.stats().unwrap().session_count, 1);
        if chunk.eof {
            break;
        }
        target = McpFileReadTarget::HandleId(chunk.handle_id);
    }
    assert_eq!(chunks, 4);
    assert_eq!(recovered, fixture.binary);
    assert!(fixture.close_file(handle_id.as_ref().unwrap()).unwrap());
    assert_eq!(fixture.registry.stats().unwrap().session_count, 0);
}

#[test]
fn mcp_file_rewrite_rejects_continuation_before_returning_another_chunk() {
    let fixture = Fixture::new();
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            0,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    rewrite_binary(&fixture);
    for offset in [opened.next_offset, opened.size] {
        let error = fixture
            .read_file(
                McpFileReadTarget::HandleId(opened.handle_id.clone()),
                offset,
                4096,
                McpFileReadEncoding::Base64,
            )
            .unwrap_err();
        assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
    }
    assert_eq!(fixture.registry.stats().unwrap().session_count, 1);
    assert!(fixture.close_file(&opened.handle_id).unwrap());
}

#[test]
fn mcp_source_revision_change_rejects_continuation_with_unchanged_file_bytes() {
    let fixture = Fixture::new();
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            0,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    let connection = fixture.case.write_session().unwrap();
    let revisions = SourceRevisionRepo::new(&*connection);
    let (_, mut content) = revisions
        .current(&fixture.case.meta.id.0, "mcp-files")
        .unwrap();
    content.acquisition_id = AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap();
    let replacement = revisions
        .bind(&fixture.case.meta.id.0, "mcp-files", &content, true)
        .unwrap();
    drop(connection);
    assert_ne!(replacement, opened.source_revision);
    assert_eq!(
        std::fs::read(fixture.temporary.path().join("evidence/binary.bin")).unwrap(),
        fixture.binary
    );
    let error = fixture
        .read_file(
            McpFileReadTarget::HandleId(opened.handle_id.clone()),
            opened.next_offset,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
    assert!(fixture.close_file(&opened.handle_id).unwrap());
}

#[test]
fn mcp_closed_handle_reports_closed_and_close_is_idempotent() {
    let fixture = Fixture::new();
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            0,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    assert!(fixture.close_file(&opened.handle_id).unwrap());
    assert!(!fixture.close_file(&opened.handle_id).unwrap());
    let error = fixture
        .read_file(
            McpFileReadTarget::HandleId(opened.handle_id),
            opened.next_offset,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_SESSION_CLOSED"));
    assert_eq!(error.recoverable(), Some(false));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 0);
}

#[test]
fn mcp_idle_handle_reports_expired_and_releases_the_session() {
    let fixture = Fixture::new();
    let registry = Arc::new(PreviewRuntimeRegistry::new(
        Duration::from_millis(500),
        2,
        1,
    ));
    let reference = fixture.file_reference("binary.bin");
    let opened = with_context(&fixture, &registry, |context| {
        read_file(
            context,
            request(McpFileReadTarget::FileRef(reference), 4096),
        )
        .unwrap()
    });
    std::thread::sleep(Duration::from_millis(650));
    let error = with_context(&fixture, &registry, |context| {
        read_file(
            context,
            request(McpFileReadTarget::HandleId(opened.handle_id.clone()), 4096),
        )
        .unwrap_err()
    });
    assert_eq!(error.code(), Some("EVIDENCE_SESSION_EXPIRED"));
    assert_eq!(error.recoverable(), Some(false));
    assert_eq!(registry.stats().unwrap().session_count, 0);
    assert!(!with_context(&fixture, &registry, |context| {
        close_file(context, &opened.handle_id).unwrap()
    }));
}

#[test]
fn mcp_foreign_case_cannot_read_close_or_observe_ended_handle_state() {
    let fixture = Fixture::new();
    let other_case = Fixture::new();
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            0,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    for closed in [false, true] {
        if closed {
            assert!(fixture.close_file(&opened.handle_id).unwrap());
        }
        with_context(&other_case, &fixture.registry, |context| {
            assert!(!close_file(context, &opened.handle_id).unwrap());
            let error = read_file(
                context,
                request(McpFileReadTarget::HandleId(opened.handle_id.clone()), 4096),
            )
            .unwrap_err();
            assert_eq!(error.code(), Some("EVIDENCE_SESSION_INVALID"));
            assert_eq!(error.recoverable(), Some(false));
        });
        assert_eq!(
            fixture.registry.stats().unwrap().session_count,
            usize::from(!closed)
        );
    }
}

#[test]
fn mcp_utf8_error_closes_a_new_session_and_preserves_an_existing_session() {
    let fixture = Fixture::new();
    let error = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            2,
            McpFileReadEncoding::Utf8,
        )
        .unwrap_err();
    assert!(matches!(error, McpHostServiceError::InvalidUtf8));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 0);
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("text.txt")),
            0,
            6,
            McpFileReadEncoding::Utf8,
        )
        .unwrap();
    assert!(matches!(&opened.content, McpFileContent::Text(text) if text == "证据"));
    let error = fixture
        .read_file(
            McpFileReadTarget::HandleId(opened.handle_id.clone()),
            0,
            2,
            McpFileReadEncoding::Utf8,
        )
        .unwrap_err();
    assert!(matches!(error, McpHostServiceError::InvalidUtf8));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 1);
    let resumed = fixture
        .read_file(
            McpFileReadTarget::HandleId(opened.handle_id.clone()),
            0,
            6,
            McpFileReadEncoding::Utf8,
        )
        .unwrap();
    assert_eq!(resumed.source_revision, opened.source_revision);
    assert!(resumed.binding.is_none());
    assert!(matches!(&resumed.content, McpFileContent::Text(text) if text == "证据"));
    assert!(fixture.close_file(&opened.handle_id).unwrap());
}

#[test]
fn mcp_invalid_lengths_are_rejected_before_opening_and_preserve_existing_sessions() {
    let fixture = Fixture::new();
    for length in [0, MCP_FILE_READ_MAX_BYTES + 1, u32::MAX] {
        let error = fixture
            .read_file(
                McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
                0,
                length,
                McpFileReadEncoding::Base64,
            )
            .unwrap_err();
        assert!(matches!(error, McpHostServiceError::Invalid(_)));
        let stats = fixture.registry.stats().unwrap();
        assert_eq!(stats.session_count, 0);
        assert_eq!(stats.ended_session_count, 0);
    }
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            0,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    for length in [0, MCP_FILE_READ_MAX_BYTES + 1] {
        let error = fixture
            .read_file(
                McpFileReadTarget::HandleId(opened.handle_id.clone()),
                opened.next_offset,
                length,
                McpFileReadEncoding::Base64,
            )
            .unwrap_err();
        assert!(matches!(error, McpHostServiceError::Invalid(_)));
        assert_eq!(fixture.registry.stats().unwrap().session_count, 1);
    }
    assert!(fixture.close_file(&opened.handle_id).unwrap());
}

#[test]
fn mcp_expected_binding_only_applies_to_file_open_and_rejects_rewritten_bytes() {
    let fixture = Fixture::new();
    let opened = fixture
        .read_file(
            McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
            0,
            4096,
            McpFileReadEncoding::Base64,
        )
        .unwrap();
    let binding = opened.binding.clone().unwrap();
    let mut existing = request(McpFileReadTarget::HandleId(opened.handle_id.clone()), 4096);
    existing.expected_session_binding = Some(binding.clone());
    let error = with_context(&fixture, &fixture.registry, |context| {
        read_file(context, existing).unwrap_err()
    });
    assert!(matches!(error, McpHostServiceError::Invalid(_)));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 1);
    assert!(fixture.close_file(&opened.handle_id).unwrap());
    let mut reopen = request(
        McpFileReadTarget::FileRef(fixture.file_reference("binary.bin")),
        4096,
    );
    reopen.expected_session_binding = Some(binding.clone());
    let unchanged = with_context(&fixture, &fixture.registry, |context| {
        read_file(context, reopen.clone()).unwrap()
    });
    assert_eq!(unchanged.binding.as_ref(), Some(&binding));
    assert!(fixture.close_file(&unchanged.handle_id).unwrap());
    rewrite_binary(&fixture);
    let error = with_context(&fixture, &fixture.registry, |context| {
        read_file(context, reopen).unwrap_err()
    });
    assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
    assert_eq!(fixture.registry.stats().unwrap().session_count, 0);
}

fn request(target: McpFileReadTarget, length: u32) -> McpFileReadRequest {
    McpFileReadRequest {
        target,
        offset: 0,
        length,
        encoding: McpFileReadEncoding::Base64,
        expected_session_binding: None,
    }
}

fn with_context<Output>(
    fixture: &Fixture,
    registry: &Arc<PreviewRuntimeRegistry>,
    operation: impl FnOnce(&McpHostFileQueryContext<'_>) -> Output,
) -> Output {
    let connection = fixture.case.write_session().unwrap();
    let bitlocker = Arc::new(BitLockerUnlockRegistry::default());
    let registry_browser = RegistryBrowserRegistry::default();
    operation(&McpHostFileQueryContext {
        query: McpHostQueryContext {
            operations: &app_services::cases::CaseOperations,
            connection: connection.read(),
            case_root: &fixture.case.case_root,
            case_meta: &fixture.case.meta,
        },
        preview_runtime: registry,
        bitlocker_runtime: &bitlocker,
        registry_browser: &registry_browser,
        managed_destination: None,
    })
}

fn rewrite_binary(fixture: &Fixture) {
    let path = fixture.temporary.path().join("evidence/binary.bin");
    let modified = path.metadata().unwrap().modified().unwrap();
    let replacement = fixture
        .binary
        .iter()
        .map(|byte| byte ^ 0x5a)
        .collect::<Vec<_>>();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&replacement).unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    assert_eq!(path.metadata().unwrap().len(), fixture.binary.len() as u64);
    assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
}
