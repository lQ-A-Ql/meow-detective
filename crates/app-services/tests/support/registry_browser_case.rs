use analysis_core::registry_browser_service::RegistryBrowserContext;
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service::PreviewRuntimeRegistry;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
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
        let scratch = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/registry-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let temp = tempfile::tempdir_in(scratch).unwrap();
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
    pub fn context<'a>(
        &'a self,
        conn: &'a (impl persistence_sqlite::CaseReadAccess + ?Sized),
    ) -> RegistryBrowserContext<'a> {
        RegistryBrowserContext {
            case_conn: conn.read(),
            case_root: &self.active.case_root,
            case_id: &self.active.meta.id,
            bitlocker: &self.bitlocker,
            preview: &self.preview,
        }
    }
    pub fn source(
        &self,
        conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
        id: &str,
        path: &Path,
        kind: DataSourceKind,
    ) -> persistence_source::SourceWriteSession {
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            source_path: path.to_path_buf(),
            kind,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(id, Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(conn)
            .insert_with_storage(&self.active.meta.id, &source, &storage)
            .unwrap();
        let physical =
            matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01).then(|| {
                evidence_access::source_runtime::content::capture(
                    path,
                    &source.kind,
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .unwrap()
            });
        let reference =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
                .bind(
                    &self.active.meta.id.0,
                    id,
                    &domain::structure::SourceRevisionContent::observed(
                        domain::structure::AcquisitionId::new("registry-browser-fixture").unwrap(),
                        physical.as_ref().map_or(0, |content| content.logical_size),
                        physical.as_ref().map(|content| content.metadata_identity()),
                    ),
                    true,
                )
                .unwrap();
        let source_conn = persistence_source::SourceWriteSession::open_or_create(
            &self.active.case_root,
            &source.id,
        )
        .unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&source_conn)
            .upsert_source_local_metadata(&CaseId(self.active.meta.id.0.clone()), &source)
            .unwrap();
        if let Some(content) = &physical {
            evidence_access::source_runtime::content::persist_registered_content(
                &source_conn,
                &reference,
                content,
            )
            .unwrap();
        }
        source_conn
    }

    pub fn source_revision(
        &self,
        conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        source: &str,
    ) -> domain::structure::SourceRevisionRef {
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
            .current(&self.active.meta.id.0, source)
            .unwrap()
            .0
    }

    pub fn file_reference(
        &self,
        conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        source: &str,
        file_id: &str,
    ) -> domain::evidence_lineage::EvidenceRef {
        let revision = self.source_revision(conn, source);
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            conn,
            &self.active.case_root,
            &revision,
        )
        .unwrap();
        domain::evidence_lineage::EvidenceRef::file(
            scope.generation_ref().unwrap(),
            domain::FileEntryId(file_id.into()),
        )
        .unwrap()
    }
}
pub fn entry(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source: &str,
    id: &str,
    path: &str,
    size: u64,
) {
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
}

pub fn publish(conn: &(impl persistence_source::SourceWriteAccess + ?Sized), source: &str) {
    let store = persistence_source::runtime::require_source_store_for_write(conn).unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            source.into(),
        )],
    )
    .unwrap();
    let receipt = store
        .write_envelope(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            key,
            &persistence_source::store::test_fixtures::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{source}"),
                source,
                1,
                source.as_bytes().to_vec(),
            ),
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &store,
        source,
        "registry-browser-fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
}
