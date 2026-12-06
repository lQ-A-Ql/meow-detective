use std::{collections::HashMap, sync::Arc};

use app_services::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    case_service,
    mcp_host_service::{
        close_file, execute_file_tool, read_file, McpFileChunk, McpFileReadEncoding,
        McpFileReadRequest, McpFileReadTarget, McpHostFileQueryContext, McpHostQueryContext,
        McpHostServiceError,
    },
    registry_browser_service::RegistryBrowserRegistry,
};
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use evidence_access::file_service;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use serde_json::Value;
use source_kernel::{
    active_case::ActiveCase,
    source_db::{self, GlobalFileId},
};

fn write_red_pixel_png(path: &std::path::Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255, 0, 0]).unwrap();
    writer.finish().unwrap();
}

pub struct Fixture {
    pub temporary: tempfile::TempDir,
    pub case: ActiveCase,
    pub registry: Arc<file_service::PreviewRuntimeRegistry>,
    bitlocker: Arc<BitLockerUnlockRegistry>,
    registry_browser: RegistryBrowserRegistry,
    ids: HashMap<String, String>,
    pub binary: Vec<u8>,
}

impl Fixture {
    pub fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let evidence = temporary.path().join("evidence");
        std::fs::create_dir_all(evidence.join("nested")).unwrap();
        std::fs::write(evidence.join("text.txt"), "证据内容\nHello MCP\n").unwrap();
        std::fs::write(evidence.join("empty.txt"), []).unwrap();
        std::fs::write(evidence.join("nested/detail.txt"), b"nested evidence").unwrap();
        write_red_pixel_png(&evidence.join("red.png"));
        let binary: Vec<_> = (0..130_001).map(|index| (index % 256) as u8).collect();
        std::fs::write(evidence.join("binary.bin"), &binary).unwrap();
        let case =
            case_service::create_case(&temporary.path().join("cases"), "MCP Files", None).unwrap();
        let source = DataSource {
            id: DataSourceId("mcp-files".into()),
            name: "evidence".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: evidence,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = DataSourceStorage::source_db(&source.id.0, Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&case.connection().unwrap())
            .insert_with_storage(&case.meta.id, &source, &storage)
            .unwrap();
        let conn = source_db::open_source_db(&case.case_root, &source.id).unwrap();
        DataSourceRepo::new(&conn)
            .upsert_source_local_metadata(&case.meta.id, &source)
            .unwrap();
        let filesystem =
            evidence_core::LogicalFsReader::open(&source.source_path, "evidence").unwrap();
        file_service::enumerate_filesystem(&conn, &source.id, &filesystem).unwrap();
        let entries = FileRepo::new(&conn)
            .find_by_data_source(&source.id)
            .unwrap();
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &case.connection().unwrap(),
        )
        .bind(
            &case.meta.id.0,
            &source.id.0,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId::new("mcp-file-fixture").unwrap(),
                entries.iter().filter_map(|entry| entry.size).sum(),
                None,
            ),
            true,
        )
        .unwrap();
        let store = persistence_source::detail::require_source_store(&conn).unwrap();
        let key = persistence_source::fjall::encode_key(
            "projection",
            &[persistence_source::fjall::KeyPart::Text(
                source.id.0.clone(),
            )],
        )
        .unwrap();
        let receipt = store
            .write_envelope(
                persistence_source::fjall::KeyspaceName::Meta,
                key,
                &persistence_source::fjall::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{}", source.id.0),
                    &source.id.0,
                    1,
                    source.id.0.as_bytes().to_vec(),
                ),
                persistence_source::fjall::PersistMode::SyncAll,
            )
            .unwrap();
        persistence_source::fjall::seal_source_generation_with_control(
            &store,
            &source.id.0,
            "mcp-file-fixture",
            &hex::encode(receipt.batch_digest),
            &std::sync::atomic::AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        let ids = entries
            .into_iter()
            .map(|entry| {
                (
                    entry.name,
                    GlobalFileId::new(source.id.clone(), entry.id).encode().0,
                )
            })
            .collect();
        Self {
            temporary,
            case,
            registry: Arc::default(),
            bitlocker: Arc::default(),
            registry_browser: RegistryBrowserRegistry::default(),
            ids,
            binary,
        }
    }

    pub fn id(&self, name: &str) -> &str {
        &self.ids[name]
    }

    pub fn call(&self, name: &str, args: Value) -> Result<Value, McpHostServiceError> {
        let sessions = self.registry.stats().unwrap().session_count;
        let conn = self.case.connection().unwrap();
        let result = execute_file_tool(
            McpHostFileQueryContext {
                query: McpHostQueryContext {
                    connection: &conn,
                    case_root: &self.case.case_root,
                    case_meta: &self.case.meta,
                },
                preview_runtime: &self.registry,
                bitlocker_runtime: &self.bitlocker,
                registry_browser: &self.registry_browser,
                managed_destination: None,
            },
            name,
            &args,
        );
        assert_eq!(
            self.registry.stats().unwrap().session_count,
            sessions,
            "Other tools must preserve existing file sessions"
        );
        result
    }

    pub fn read_file(
        &self,
        target: McpFileReadTarget,
        offset: u64,
        length: u32,
        encoding: McpFileReadEncoding,
    ) -> Result<McpFileChunk, McpHostServiceError> {
        let conn = self.case.connection().unwrap();
        read_file(
            &McpHostFileQueryContext {
                query: McpHostQueryContext {
                    connection: &conn,
                    case_root: &self.case.case_root,
                    case_meta: &self.case.meta,
                },
                preview_runtime: &self.registry,
                bitlocker_runtime: &self.bitlocker,
                registry_browser: &self.registry_browser,
                managed_destination: None,
            },
            McpFileReadRequest {
                target,
                offset,
                length,
                encoding,
                expected_binding: None,
            },
        )
    }

    pub fn close_file(&self, handle_id: &str) -> Result<bool, McpHostServiceError> {
        let conn = self.case.connection().unwrap();
        close_file(
            &McpHostFileQueryContext {
                query: McpHostQueryContext {
                    connection: &conn,
                    case_root: &self.case.case_root,
                    case_meta: &self.case.meta,
                },
                preview_runtime: &self.registry,
                bitlocker_runtime: &self.bitlocker,
                registry_browser: &self.registry_browser,
                managed_destination: None,
            },
            handle_id,
        )
    }
}
