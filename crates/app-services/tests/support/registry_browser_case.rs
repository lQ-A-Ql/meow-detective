use app_services::{
    bitlocker_runtime::BitLockerUnlockRegistry, registry_browser_service::RegistryBrowserContext,
};
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use evidence_access::file_service::PreviewRuntimeRegistry;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use source_kernel::active_case::ActiveCase;
use std::{path::Path, sync::Arc};

pub struct BrowserCase {
    pub temp: tempfile::TempDir,
    pub active: ActiveCase,
    pub bitlocker: Arc<BitLockerUnlockRegistry>,
    pub preview: PreviewRuntimeRegistry,
}
impl BrowserCase {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let active = app_services::case_service::create_case(
            &temp.path().join("cases"),
            "registry-browser-test",
            None,
        )
        .unwrap();
        Self {
            temp,
            active,
            bitlocker: Arc::new(BitLockerUnlockRegistry::default()),
            preview: PreviewRuntimeRegistry::default(),
        }
    }
    pub fn context<'a>(&'a self, conn: &'a rusqlite::Connection) -> RegistryBrowserContext<'a> {
        RegistryBrowserContext {
            case_conn: conn,
            case_root: &self.active.case_root,
            case_id: &self.active.meta.id,
            bitlocker: &self.bitlocker,
            preview: &self.preview,
        }
    }
    pub fn source(
        &self,
        conn: &rusqlite::Connection,
        id: &str,
        path: &Path,
        kind: DataSourceKind,
    ) -> rusqlite::Connection {
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            source_path: path.to_path_buf(),
            kind,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = DataSourceStorage::source_db(id, Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(conn)
            .insert_with_storage(&self.active.meta.id, &source, &storage)
            .unwrap();
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
            .bind(
                &self.active.meta.id.0,
                id,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId::new("registry-browser-fixture").unwrap(),
                    0,
                    None,
                ),
                true,
            )
            .unwrap();
        let source_conn =
            source_kernel::source_db::open_source_db(&self.active.case_root, &source.id).unwrap();
        DataSourceRepo::new(&source_conn)
            .upsert_source_local_metadata(&CaseId(self.active.meta.id.0.clone()), &source)
            .unwrap();
        source_conn
    }
}
pub fn entry(conn: &rusqlite::Connection, source: &str, id: &str, path: &str, size: u64) {
    let name = path.rsplit('/').next().unwrap();
    persistence_source::repositories::file_repo::FileRepo::new(conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId(id.to_string()),
            parent_id: None,
            data_source_id: DataSourceId(source.to_string()),
            path: path.to_string(),
            name: name.to_string(),
            entry_type: EntryType::File,
            size: Some(size),
            ext: path.rsplit_once('.').map(|(_, ext)| ext.to_string()),
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    let store = persistence_source::detail::require_source_store(conn).unwrap();
    let key = persistence_source::fjall::encode_key(
        "projection",
        &[persistence_source::fjall::KeyPart::Text(source.into())],
    )
    .unwrap();
    store
        .write_envelope(
            persistence_source::fjall::KeyspaceName::Meta,
            key,
            &persistence_source::fjall::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{source}"),
                source,
                1,
                source.as_bytes().to_vec(),
            ),
            persistence_source::fjall::PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::fjall::replace_source_generation(
        &store,
        source,
        "registry-browser-fixture",
        &"a".repeat(64),
    )
    .unwrap();
}
