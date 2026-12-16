#![allow(dead_code)]

use domain::{
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use std::path::Path;
pub struct EvidenceCase {
    pub temp: tempfile::TempDir,
    pub active: source_kernel::active_case::ActiveCase,
}
impl EvidenceCase {
    pub fn file_reference(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        file_id: &str,
    ) -> domain::evidence_lineage::EvidenceRef {
        evidence_access::file_service::get_file_metadata_for_case(
            connection,
            &self.active.case_root,
            &self.active.meta.id,
            file_id,
        )
        .unwrap()
        .evidence_ref
    }
    pub fn new() -> Self {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.codex-tmp/evidence-fixtures");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let temp = tempfile::tempdir_in(workspace).unwrap();
        let active = app_services::case_service::create_case(
            &temp.path().join("cases"),
            "evidence-test",
            None,
        )
        .unwrap();
        Self { temp, active }
    }
    pub fn source(
        &self,
        conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
        id: &str,
        path: &Path,
        kind: DataSourceKind,
    ) -> persistence_source::SourceWriteSession {
        let local = self.building_source(conn, id, path, kind);
        publish_source(&local, id);
        local
    }

    pub fn building_source(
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
        let content = matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01).then(|| {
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
                    &source.id.0,
                    &domain::structure::SourceRevisionContent::observed(
                        domain::structure::AcquisitionId::new("evidence-fixture").unwrap(),
                        if let Some(content) = &content {
                            content.logical_size
                        } else if path.is_file() {
                            path.metadata().unwrap().len()
                        } else {
                            0
                        },
                        content.as_ref().map(|content| content.metadata_identity()),
                    ),
                    true,
                )
                .unwrap();
        let local = persistence_source::SourceWriteSession::open_or_create(
            &self.active.case_root,
            &source.id,
        )
        .unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&local)
            .upsert_source_local_metadata(&self.active.meta.id, &source)
            .unwrap();
        if let Some(content) = &content {
            evidence_access::source_runtime::content::persist_registered_content(
                &local, &reference, content,
            )
            .unwrap();
        }
        local
    }
}
pub fn entry(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source: &str,
    id: &str,
    path: &str,
    size: u64,
) {
    entry_with_metadata(conn, source, id, path, size, EntryType::File, None);
    publish_source(conn, source);
}

pub fn entry_with_metadata(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source: &str,
    id: &str,
    path: &str,
    size: u64,
    entry_type: EntryType,
    unix_mode: Option<u32>,
) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let partition_index = path
        .strip_prefix("[P")
        .and_then(|rest| rest.split_once(']'))
        .and_then(|(index, _)| index.parse::<u32>().ok());
    FileRepo::new(conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId(id.to_string()),
            parent_id: None,
            data_source_id: DataSourceId(source.to_string()),
            path: path.to_string(),
            name: name.to_string(),
            entry_type,
            size: Some(size),
            ext: path.rsplit_once('.').map(|(_, ext)| ext.to_string()),
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: false,
            archive: false,
            unix_mode,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    if let Some(partition_index) = partition_index {
        FileRepo::new(conn)
            .set_partition_index_by_id(&FileEntryId(id.to_string()), partition_index as usize)
            .unwrap();
    }
}

pub fn publish_source(conn: &(impl persistence_source::SourceWriteAccess + ?Sized), id: &str) {
    let source_id = DataSourceId(id.into());
    let store = persistence_source::runtime::open_store_for_write(conn)
        .unwrap()
        .unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            source_id.0.clone(),
        )],
    )
    .unwrap();
    let marker = persistence_source::store::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{}", source_id.0),
        &source_id.0,
        1,
        source_id.0.as_bytes().to_vec(),
    );
    let receipt = store
        .write_envelope(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &store,
        id,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
}
