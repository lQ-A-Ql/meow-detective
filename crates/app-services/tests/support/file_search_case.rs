use app_services::case_service;
use chrono::Utc;
use domain::{
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use search::{SearchFileDocument, SearchIndex};
use source_kernel::active_case::ActiveCase;
use std::path::PathBuf;

#[path = "search_catalog_publication.rs"]
mod catalog_publication;

pub struct SearchCase {
    pub active: ActiveCase,
    _temporary: tempfile::TempDir,
}

impl SearchCase {
    pub fn new() -> Self {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/search-case");
        std::fs::create_dir_all(&workspace).unwrap();
        let temporary = tempfile::tempdir_in(workspace).unwrap();
        let active =
            case_service::create_case(&temporary.path().join("case"), "search pool", None).unwrap();
        Self {
            active,
            _temporary: temporary,
        }
    }

    pub fn add_source(&self, id: &str, documents: &[SearchFileDocument]) {
        self.active
            .with_write(|connection| -> persistence_sqlite::DbResult<_> {
                let source = DataSource {
                    id: DataSourceId(id.to_owned()),
                    name: id.to_owned(),
                    kind: DataSourceKind::LogicalDirectory,
                    source_path: self.active.case_root.join("evidence").join(id),
                    imported_at: Utc::now(),
                    provenance: DataSourceProvenance::unknown(),
                };
                let mut storage =
                    persistence_source::control::source_storage(id, Some("linux"), None);
                storage.import_state = "ready".to_owned();
                DataSourceRepo::new(connection).insert_with_storage(
                    &self.active.meta.id,
                    &source,
                    &storage,
                )?;
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    connection,
                )
                .bind(
                    &self.active.meta.id.0,
                    id,
                    &domain::structure::SourceRevisionContent::observed(
                        domain::structure::AcquisitionId(id.into()),
                        0,
                        None,
                    ),
                    false,
                )?;
                let local = persistence_source::SourceWriteSession::open_or_create(
                    &self.active.case_root,
                    &source.id,
                )?;
                persistence_source::repositories::datasource_repo::DataSourceRepo::new(&local)
                    .upsert_source_local_metadata(&self.active.meta.id, &source)?;
                Ok(())
            })
            .unwrap();
        self.add_documents(id, documents);
    }

    pub fn add_documents(&self, id: &str, documents: &[SearchFileDocument]) {
        let source_id = DataSourceId(id.to_owned());
        let local = persistence_source::SourceWriteSession::open_or_create(
            &self.active.case_root,
            &source_id,
        )
        .unwrap();
        let entries = documents
            .iter()
            .map(|document| FileEntry {
                id: FileEntryId(document.file_id.clone()),
                parent_id: None,
                data_source_id: source_id.clone(),
                path: document.path.clone(),
                name: document.name.clone(),
                entry_type: EntryType::File,
                size: document.size,
                ext: Some(document.extension.clone()),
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
            })
            .collect::<Vec<_>>();
        catalog_publication::publish(&local, id, &entries);
        let handle = persistence_source::runtime::open_source_read_write(
            &self.active.case_root,
            &source_id.0,
        )
        .unwrap();
        super::fjall_projection::mark_source_projection_complete(&handle, id);
        drop(handle);
        let index = SearchIndex::create(&self.index_path(id)).unwrap();
        let mut writer = index.metadata_writer().unwrap();
        writer.add_documents(documents).unwrap();
        writer.commit().unwrap();
        let scope = self.active.with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let (reference, _) =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
                    .current(&self.active.meta.id.0, id)?;
            source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
                &self.active.case_root,
                &reference,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        }).unwrap();
        import_core::search_metadata_projection::publish_generation(
            &local,
            &scope,
            &self.index_path(id),
            &import_core::search_metadata_projection::input_revision(&local).unwrap(),
            index.generation(),
            index.schema_version(),
        )
        .unwrap();
    }

    pub fn index_path(&self, source_id: &str) -> PathBuf {
        self.active
            .case_root
            .join("sources")
            .join(source_id)
            .join("index")
    }
}

impl Drop for SearchCase {
    fn drop(&mut self) {
        app_services::search_service::clear_case_file_search_cache(&self.active.meta.id.0).unwrap();
    }
}

pub fn document(index: usize) -> SearchFileDocument {
    SearchFileDocument {
        file_id: format!("f{index}"),
        name: format!("{index:03}.txt"),
        path: format!("/{index:03}.txt"),
        extension: "txt".to_owned(),
        entry_type: "file".to_owned(),
        size: Some(index as u64),
        modified_at: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
    }
}
