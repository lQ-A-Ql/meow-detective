use persistence_sqlite::CaseReadAccess;
use std::{collections::HashMap, sync::Arc};

use analysis_core::registry_browser_service::RegistryBrowserRegistry;
use app_services::cases as case_service;
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service;
use mcp_adapter::{
    close_file, execute_file_tool, read_file, McpFileChunk, McpFileReadEncoding,
    McpFileReadRequest, McpFileReadTarget, McpHostFileQueryContext, McpHostQueryContext,
    McpHostServiceError,
};
use persistence_source::control::GlobalFileId;
use persistence_source::repositories::FileRepo;
use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::DataSourceRepo;
use serde_json::Value;
use source_kernel::source_db::ActiveCase;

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
        let mut storage =
            persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&*case.write_session().unwrap())
            .insert_with_storage(&case.meta.id, &source, &storage)
            .unwrap();
        let conn = SourceWriteSession::open_or_create(&case.case_root, &source.id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&conn)
            .upsert_source_local_metadata(&case.meta.id, &source)
            .unwrap();
        let filesystem =
            evidence_core::LogicalFsReader::open(&source.source_path, "evidence").unwrap();
        file_service::enumerate_filesystem(&conn, &source.id, &filesystem).unwrap();
        let entries = FileRepo::new(&conn)
            .find_by_data_source(&source.id)
            .unwrap();
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*case.write_session().unwrap())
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
        let store = conn.open_store_for_write().unwrap().unwrap();
        let key = persistence_source::test_fixtures::encode_key(
            "projection",
            &[persistence_source::test_fixtures::KeyPart::Text(
                source.id.0.clone(),
            )],
        )
        .unwrap();
        let receipt = store
            .write_envelope(
                persistence_source::test_fixtures::KeyspaceName::Meta,
                key,
                &persistence_source::test_fixtures::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{}", source.id.0),
                    &source.id.0,
                    1,
                    source.id.0.as_bytes().to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        persistence_source::store::seal_source_generation_with_control(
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

    pub fn file_reference(&self, name: &str) -> domain::evidence_lineage::EvidenceRef {
        let connection = self.case.write_session().unwrap();
        evidence_access::file_service::get_file_metadata_for_case(
            &*connection,
            &self.case.case_root,
            &self.case.meta.id,
            self.id(name),
        )
        .unwrap()
        .evidence_ref
    }

    pub fn file_reference_json(&self, name: &str) -> Value {
        transport::proto_json::to_value(
            "meow.evidence.v1.EvidenceRef",
            &transport::evidence_reference::to_proto(&self.file_reference(name)).unwrap(),
        )
        .unwrap()
    }

    pub fn call(&self, name: &str, args: Value) -> Result<Value, McpHostServiceError> {
        let sessions = self.registry.stats().unwrap().session_count;
        let conn = self.case.write_session().unwrap();
        let context = McpHostFileQueryContext {
            query: McpHostQueryContext {
                operations: &app_services::cases::CaseOperations,
                connection: conn.read(),
                case_root: &self.case.case_root,
                case_meta: &self.case.meta,
            },
            preview_runtime: &self.registry,
            bitlocker_runtime: &self.bitlocker,
            registry_browser: &self.registry_browser,
        };
        let result = match name {
            "forensics.list_files" => {
                let request: transport::proto::meow::mcp::v1::HostListFilesRequest =
                    transport::proto_json::from_value("meow.mcp.v1.HostListFilesRequest", args)
                        .map_err(|_| McpHostServiceError::InvalidInput)?;
                let page = mcp_adapter::list_files(
                    &context.query,
                    &request.data_source_id,
                    &domain::file_catalog::FileRowsRequest {
                        parent_id: request.parent_id,
                        offset: request.offset.unwrap_or(0),
                        limit: request.limit.unwrap_or(100),
                        ..Default::default()
                    },
                )?;
                let page = transport::catalog::page(page)
                    .map_err(|error| McpHostServiceError::Invalid(error.message))?;
                transport::proto_json::to_value("meow.evidence.v1.FileRowsPage", &page)
                    .map_err(Into::into)
            }
            "forensics.get_file_metadata" => {
                let request: transport::proto::meow::evidence::v1::GetFileMetadataRequest =
                    transport::proto_json::from_value(
                        "meow.evidence.v1.GetFileMetadataRequest",
                        args,
                    )
                    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
                let file_ref = request.file_ref.ok_or(McpHostServiceError::InvalidInput)?;
                let file_ref = transport::evidence_reference::file_from_proto(&file_ref)
                    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
                let row = mcp_adapter::file_metadata(&context.query, &file_ref)?;
                let row = transport::catalog::row(row)
                    .map_err(|error| McpHostServiceError::Invalid(error.message))?;
                transport::proto_json::to_value("meow.evidence.v1.FileEntryRow", &row)
                    .map_err(Into::into)
            }
            "forensics.extract_file" => {
                let request: transport::proto::meow::mcp::v1::ExtractEvidenceFileRequest =
                    transport::proto_json::from_value(
                        "meow.mcp.v1.ExtractEvidenceFileRequest",
                        args,
                    )
                    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
                let request = mcp_adapter::McpFileExtractionRequest {
                    file_ref: transport::evidence_reference::from_proto(
                        &request.file_ref.ok_or(McpHostServiceError::InvalidInput)?,
                    )
                    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
                    destination_path: request.destination_path.map(Into::into),
                    relative_path: request.relative_path,
                    overwrite: request.overwrite,
                };
                let result = mcp_adapter::extract_file(
                    context.query.operations,
                    case_operations::FileRuntime {
                        preview: context.preview_runtime,
                        bitlocker: context.bitlocker_runtime,
                    },
                    &case_operations::FileWriteCase::new(
                        &*conn,
                        context.query.case_root,
                        &context.query.case_meta.id,
                    ),
                    false,
                    &request,
                )?;
                let extraction = transport::catalog::extraction(result)
                    .map_err(|error| McpHostServiceError::Invalid(error.message))?;
                transport::proto_json::to_value(
                    "meow.evidence.v1.FileExtractionResult",
                    &extraction,
                )
                .map_err(Into::into)
            }
            _ => execute_file_tool(context, name, &args),
        };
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
        let conn = self.case.write_session().unwrap();
        read_file(
            &McpHostFileQueryContext {
                query: McpHostQueryContext {
                    operations: &app_services::cases::CaseOperations,
                    connection: conn.read(),
                    case_root: &self.case.case_root,
                    case_meta: &self.case.meta,
                },
                preview_runtime: &self.registry,
                bitlocker_runtime: &self.bitlocker,
                registry_browser: &self.registry_browser,
            },
            McpFileReadRequest {
                target,
                offset,
                length,
                encoding,
                expected_session_binding: None,
            },
        )
    }

    pub fn close_file(&self, handle_id: &str) -> Result<bool, McpHostServiceError> {
        let conn = self.case.write_session().unwrap();
        close_file(
            &McpHostFileQueryContext {
                query: McpHostQueryContext {
                    operations: &app_services::cases::CaseOperations,
                    connection: conn.read(),
                    case_root: &self.case.case_root,
                    case_meta: &self.case.meta,
                },
                preview_runtime: &self.registry,
                bitlocker_runtime: &self.bitlocker,
                registry_browser: &self.registry_browser,
            },
            handle_id,
        )
    }
}
