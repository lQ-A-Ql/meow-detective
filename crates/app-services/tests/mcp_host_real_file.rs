//! Opt-in read-only MCP regression against an already imported private case.
use std::{path::PathBuf, sync::Arc};

use app_services::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    mcp_host_service::{
        close_file, execute_file_tool, read_file, McpFileContent, McpFileReadEncoding,
        McpFileReadRequest, McpFileReadTarget, McpHostFileQueryContext, McpHostQueryContext,
    },
    registry_browser_service::RegistryBrowserRegistry,
};
use domain::{CaseMeta, FileEntryId};
use evidence_access::file_service::PreviewRuntimeRegistry;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use source_kernel::source_db::GlobalFileId;

#[test]
#[ignore = "requires an explicitly selected private case, file and expected prefix"]
fn imported_e01_file_is_read_losslessly_through_mcp_in_bounded_chunks() {
    let root = PathBuf::from(
        std::env::var_os("FORENSICS_MCP_CASE_ROOT").expect("set FORENSICS_MCP_CASE_ROOT"),
    );
    let file_id = std::env::var("FORENSICS_MCP_FILE_ID").expect("set FORENSICS_MCP_FILE_ID");
    let prefix = hex::decode(
        std::env::var("FORENSICS_MCP_EXPECTED_PREFIX_HEX")
            .expect("set FORENSICS_MCP_EXPECTED_PREFIX_HEX"),
    )
    .unwrap();
    assert!(
        !prefix.is_empty(),
        "An independent prefix oracle is required"
    );
    let meta: CaseMeta =
        serde_json::from_slice(&std::fs::read(root.join("case.json")).unwrap()).unwrap();
    let conn = rusqlite::Connection::open_with_flags(
        root.join("app.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let global = GlobalFileId::parse(&FileEntryId(file_id.clone())).unwrap();
    let source = DataSourceRepo::new(&conn)
        .find_by_case(&meta.id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == global.data_source_id)
        .unwrap();
    assert_eq!(source.kind, domain::DataSourceKind::E01);
    let before = std::fs::metadata(&source.source_path).unwrap();
    let registry = Arc::new(PreviewRuntimeRegistry::default());
    let bitlocker = Arc::new(BitLockerUnlockRegistry::default());
    let registry_browser = RegistryBrowserRegistry::default();
    let call = |name, args: Value| {
        execute_file_tool(
            McpHostFileQueryContext {
                query: McpHostQueryContext {
                    connection: &conn,
                    case_root: &root,
                    case_meta: &meta,
                },
                preview_runtime: &registry,
                bitlocker_runtime: &bitlocker,
                registry_browser: &registry_browser,
                managed_destination: None,
            },
            name,
            &args,
        )
        .unwrap()
    };
    let metadata = call("forensics.get_file_metadata", json!({"fileId":file_id}));
    let size = metadata["size"].as_u64().unwrap();
    assert!(
        size > 0 && size <= 8 * 1024 * 1024,
        "Select a nonempty file up to 8 MiB"
    );
    let mut content = Vec::new();
    let mut chunks = 0;
    let mut offset = 0u64;
    let mut target = McpFileReadTarget::FileId(file_id.clone());
    let context = McpHostFileQueryContext {
        query: McpHostQueryContext {
            connection: &conn,
            case_root: &root,
            case_meta: &meta,
        },
        preview_runtime: &registry,
        bitlocker_runtime: &bitlocker,
        registry_browser: &registry_browser,
        managed_destination: None,
    };
    loop {
        let chunk = read_file(
            &context,
            McpFileReadRequest {
                target,
                offset,
                length: 65_536,
                encoding: McpFileReadEncoding::Base64,
                expected_binding: None,
            },
        )
        .unwrap();
        let McpFileContent::Bytes(bytes) = chunk.content else {
            panic!("base64 read must return raw bytes to the service caller")
        };
        assert!(!bytes.is_empty() && bytes.len() <= 65536);
        assert_eq!(chunk.bytes_read as usize, bytes.len());
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(chunk.chunk_sha256, digest);
        content.extend(bytes);
        chunks += 1;
        offset = chunk.next_offset;
        target = McpFileReadTarget::HandleId(chunk.handle_id.clone());
        assert_eq!(registry.stats().unwrap().session_count, 1);
        if chunk.eof {
            assert!(close_file(&context, &chunk.handle_id).unwrap());
            break;
        }
        assert!(offset < size);
    }
    assert_eq!(content.len() as u64, size);
    assert!(
        content.starts_with(&prefix),
        "Evidence prefix must match the independent oracle; actual first 16 bytes={}",
        hex::encode(&content[..content.len().min(16)])
    );
    let eof = read_file(
        &context,
        McpFileReadRequest {
            target: McpFileReadTarget::FileId(file_id.clone()),
            offset: size,
            length: 65_536,
            encoding: McpFileReadEncoding::Base64,
            expected_binding: None,
        },
    )
    .unwrap();
    assert_eq!(eof.bytes_read, 0);
    assert!(eof.eof);
    assert!(close_file(&context, &eof.handle_id).unwrap());
    let digest = hex::encode(Sha256::digest(&content));
    if let Some(expected) = metadata["hashSha256"].as_str() {
        assert_eq!(digest, expected.to_lowercase());
    }
    let after = std::fs::metadata(&source.source_path).unwrap();
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
    println!("E01 MCP file read passed: bytes={size}, chunks={chunks}, sha256={digest}, prefix_oracle=true, handles=0");
}

#[test]
#[ignore = "requires a private WOF-backed PE file and independently verified plaintext hash"]
fn imported_wof_file_matches_independent_plaintext_oracle() {
    let root = PathBuf::from(
        std::env::var_os("FORENSICS_MCP_CASE_ROOT").expect("set FORENSICS_MCP_CASE_ROOT"),
    );
    let file_id =
        std::env::var("FORENSICS_MCP_WOF_FILE_ID").expect("set FORENSICS_MCP_WOF_FILE_ID");
    let expected_hash = std::env::var("FORENSICS_MCP_WOF_EXPECTED_SHA256")
        .expect("set FORENSICS_MCP_WOF_EXPECTED_SHA256 from an independent decoder");
    let meta: CaseMeta =
        serde_json::from_slice(&std::fs::read(root.join("case.json")).unwrap()).unwrap();
    let conn = rusqlite::Connection::open_with_flags(
        root.join("app.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let registry = Arc::new(PreviewRuntimeRegistry::default());
    let bitlocker = Arc::new(BitLockerUnlockRegistry::default());
    let registry_browser = RegistryBrowserRegistry::default();
    let mut plaintext = Vec::new();
    let mut blocks = 0;
    let mut offset = 0u64;
    let mut target = McpFileReadTarget::FileId(file_id.clone());
    let context = McpHostFileQueryContext {
        query: McpHostQueryContext {
            connection: &conn,
            case_root: &root,
            case_meta: &meta,
        },
        preview_runtime: &registry,
        bitlocker_runtime: &bitlocker,
        registry_browser: &registry_browser,
        managed_destination: None,
    };
    loop {
        let result = read_file(
            &context,
            McpFileReadRequest {
                target,
                offset,
                length: 65_536,
                encoding: McpFileReadEncoding::Base64,
                expected_binding: None,
            },
        )
        .unwrap();
        let McpFileContent::Bytes(bytes) = result.content else {
            panic!("base64 read must return raw bytes to the service caller")
        };
        assert!(!bytes.is_empty() && bytes.len() <= 65536);
        plaintext.extend(bytes);
        blocks += 1;
        offset = result.next_offset;
        target = McpFileReadTarget::HandleId(result.handle_id.clone());
        assert_eq!(registry.stats().unwrap().session_count, 1);
        if result.eof {
            assert!(close_file(&context, &result.handle_id).unwrap());
            break;
        }
        assert!(offset < result.size);
    }
    assert_eq!(&plaintext[..2], b"MZ");
    let pe_offset = u32::from_le_bytes(plaintext[60..64].try_into().unwrap()) as usize;
    assert_eq!(&plaintext[pe_offset..pe_offset + 4], b"PE\0\0");
    let hash = hex::encode(Sha256::digest(&plaintext));
    assert_eq!(hash, expected_hash.to_lowercase());
    assert_eq!(registry.stats().unwrap().session_count, 0);
    println!(
        "WOF MCP PE verified: bytes={}, blocks={blocks}, sha256={hash}, handles=0",
        plaintext.len()
    );
}
