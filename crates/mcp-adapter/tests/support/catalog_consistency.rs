#[path = "evidence_case.rs"]
mod evidence;

use app_services::evidence::{self as catalog, EvidenceContext};
use domain::evidence_lineage::EvidenceRef;
use domain::file_catalog::{FileDirectoryRowsRequest, FileRowsPage, FileRowsRequest};
use domain::{DataSourceId, DataSourceKind, EntryType, FileEntry, FileEntryId};
use mcp_adapter::{McpHostQueryContext, McpHostServiceError};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadSession, CaseWriteSession};

pub const SOURCE: &str = "catalog-a";
pub const OTHER: &str = "catalog-b";
pub const BYTES: &[u8] = b"catalog evidence";

pub struct Fixture {
    pub case: evidence::EvidenceCase,
}

impl Fixture {
    pub fn new() -> Self {
        let case = evidence::EvidenceCase::new();
        {
            let connection = case.active.write_session().unwrap();
            for (id, name) in [(SOURCE, "report.txt"), (OTHER, "other.txt")] {
                let path = case.temp.path().join(id);
                std::fs::create_dir_all(path.join("folder/sub")).unwrap();
                for (file, bytes) in [
                    (name, BYTES),
                    (".hidden.txt", b"hidden".as_slice()),
                    ("system.bin", b"system".as_slice()),
                    ("file10.log", b"ten".as_slice()),
                ] {
                    std::fs::write(path.join("folder").join(file), bytes).unwrap();
                }
                let source =
                    case.building_source(&connection, id, &path, DataSourceKind::LogicalDirectory);
                let mut entries = vec![
                    entry(id, "directory", None, "folder", EntryType::Directory, None),
                    entry(
                        id,
                        "file",
                        Some("directory"),
                        &format!("folder/{name}"),
                        EntryType::File,
                        Some(BYTES.len() as u64),
                    ),
                    entry(
                        id,
                        "hidden",
                        Some("directory"),
                        "folder/.hidden.txt",
                        EntryType::File,
                        Some(6),
                    ),
                    entry(
                        id,
                        "system",
                        Some("directory"),
                        "folder/system.bin",
                        EntryType::File,
                        Some(6),
                    ),
                    entry(
                        id,
                        "file10",
                        Some("directory"),
                        "folder/file10.log",
                        EntryType::File,
                        Some(3),
                    ),
                    entry(
                        id,
                        "nested",
                        Some("directory"),
                        "folder/sub",
                        EntryType::Directory,
                        None,
                    ),
                ];
                entries[2].hidden = true;
                entries[3].system = true;
                FileRepo::new(&source).insert_batch(&entries).unwrap();
                evidence::publish_source(&source, id);
            }
        }
        Self { case }
    }

    pub fn reader(&self) -> CaseReadSession {
        CaseReadSession::open(&self.case.active.db_path()).unwrap()
    }

    pub fn writer(&self) -> CaseWriteSession {
        CaseWriteSession::open_existing(&self.case.active.db_path()).unwrap()
    }

    pub fn source(&self) -> persistence_source::SourceWriteSession {
        persistence_source::SourceWriteSession::open_registered(
            &self.writer(),
            &self.case.active.case_root,
            &DataSourceId(SOURCE.into()),
        )
        .unwrap()
    }

    pub fn file_ref(&self, connection: &impl CaseReadAccess, id: &str) -> EvidenceRef {
        self.case.file_reference(connection, id)
    }

    pub fn desktop(
        &self,
        connection: &impl CaseReadAccess,
        directory_ref: &EvidenceRef,
        options: &FileRowsRequest,
    ) -> Result<FileRowsPage, evidence_access::file_service::FileServiceError> {
        catalog::rows(
            &EvidenceContext {
                connection: connection.read(),
                case_root: &self.case.active.case_root,
                case_id: &self.case.active.meta.id,
            },
            &FileDirectoryRowsRequest {
                directory_ref: directory_ref.clone(),
                options: FileRowsRequest {
                    parent_id: None,
                    ..options.clone()
                },
            },
        )
    }

    pub fn mcp(
        &self,
        connection: &impl CaseReadAccess,
        source: &str,
        request: &FileRowsRequest,
    ) -> Result<FileRowsPage, McpHostServiceError> {
        mcp_adapter::list_files(
            &McpHostQueryContext::new(
                &app_services::cases::CaseOperations,
                connection.read(),
                &self.case.active.case_root,
                &self.case.active.meta,
            )
            .unwrap(),
            source,
            request,
        )
    }

    pub fn context<'a>(&'a self, connection: &'a impl CaseReadAccess) -> McpHostQueryContext<'a> {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            connection.read(),
            &self.case.active.case_root,
            &self.case.active.meta,
        )
        .unwrap()
    }

    pub fn calculate_digest(&self) -> String {
        let mut writer = self.writer();
        let (reference, _) = persistence_sqlite::repositories::SourceRevisionRepo::new(&writer)
            .current(&self.case.active.meta.id.0, SOURCE)
            .unwrap();
        let read_scope = source_kernel::source_runtime::acquire_published_scope(
            &self.case.active.case_root,
            &reference,
        )
        .unwrap();
        let digest = evidence_access::digest_service::calculate_evidence_digest_with_scope(
            &mut writer,
            &self.case.active.case_root,
            &self.case.active.meta.id,
            domain::evidence_task::DigestScope::File,
            domain::evidence_task::DigestAlgorithm::Sha256,
            evidence_access::digest_service::DigestTarget {
                data_source_id: Some(SOURCE),
                file_id: Some(&global(SOURCE, "file")),
                partition_index: None,
            },
            evidence_access::digest_service::DigestExecution {
                cancelled: &std::sync::atomic::AtomicBool::new(false),
                progress: &|_, _| {},
            },
            &read_scope,
        )
        .unwrap();
        assert_eq!(digest.byte_length, BYTES.len() as u64);
        digest.value
    }
}

pub fn global(source: &str, id: &str) -> String {
    persistence_source::control::GlobalFileId::new(
        DataSourceId(source.into()),
        FileEntryId(id.into()),
    )
    .encode()
    .0
}

pub fn request(parent: Option<&str>) -> FileRowsRequest {
    FileRowsRequest {
        parent_id: parent.map(str::to_owned),
        limit: 2,
        show_hidden: true,
        ..Default::default()
    }
}

pub fn page_json(page: FileRowsPage) -> serde_json::Value {
    let page = transport::catalog::page(page).unwrap();
    transport::proto_json::to_value("meow.evidence.v1.FileRowsPage", &page).unwrap()
}

fn entry(
    source: &str,
    id: &str,
    parent: Option<&str>,
    path: &str,
    entry_type: EntryType,
    size: Option<u64>,
) -> FileEntry {
    FileEntry {
        id: FileEntryId(id.into()),
        parent_id: parent.map(|id| FileEntryId(id.into())),
        data_source_id: DataSourceId(source.into()),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        entry_type,
        size,
        ext: path.rsplit_once('.').map(|(_, ext)| ext.into()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: Some(chrono::DateTime::from_timestamp(size.unwrap_or(0) as i64, 0).unwrap()),
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}
