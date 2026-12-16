use super::kernel;
#[path = "../../../persistence-source/tests/support/catalog_successor.rs"]
pub mod successor;
use std::{collections::BTreeSet, path::PathBuf};

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, NamespaceOrdering, NamespaceQuery, SourceRevisionContent, SourceRevisionRef,
    },
    CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType,
    FileEntry, FileEntryId,
};
use kernel::source_runtime::{FILE_NAMESPACE_ORDERING_ID, FILE_NAMESPACE_PROJECTION};
use persistence_source::repositories::DataSourceRepo as SourceDataSourceRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::store;
use persistence_source::test_fixtures;
use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseWriteSession;
use sha2::{Digest, Sha256};

pub struct Fixture {
    pub root: tempfile::TempDir,
    pub case: CaseWriteSession,
    pub source: SourceRevisionRef,
}

impl Fixture {
    pub fn new(count: usize) -> Self {
        Self::with_entries((0..count).map(|index| entry(index, None, false)).collect())
    }

    pub fn with_entries(mut entries: Vec<FileEntry>) -> Self {
        let parent =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-namespace-snapshot");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        std::fs::create_dir_all(root.path().join("artifacts/objects")).unwrap();
        let case = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        case.run_migrations().unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&case)
            .create(&CaseMeta {
                id: case_id.clone(),
                name: "Namespace catalog".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        let source_id = DataSourceId(uuid::Uuid::new_v4().to_string());
        let input = root.path().join("evidence-directory");
        std::fs::create_dir_all(&input).unwrap();
        let source = DataSource {
            id: source_id.clone(),
            name: "Catalog input".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: input,
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(&source_id.0, None, None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&case)
            .insert_with_storage(&case_id, &source, &storage)
            .unwrap();
        let control = SourceWriteSession::open_or_create(root.path(), &source_id).unwrap();
        SourceDataSourceRepo::new(&control)
            .upsert_source_local_metadata(&case_id, &source)
            .unwrap();
        for entry in &mut entries {
            entry.data_source_id = source_id.clone();
        }
        for batch in entries.chunks(512) {
            FileRepo::new(&control)
                .insert_batch_unchecked(batch)
                .unwrap();
        }
        let projection = seal(&control, &source_id.0, "catalog-import");
        let reference = SourceRevisionRepo::new(&case)
            .bind(
                &case_id.0,
                &source_id.0,
                &SourceRevisionContent::observed(
                    AcquisitionId::new(format!("capture:{}", source_id.0)).unwrap(),
                    entries.iter().filter_map(|entry| entry.size).sum(),
                    Some(projection),
                ),
                true,
            )
            .unwrap();
        drop(control);
        Self {
            root,
            case,
            source: reference,
        }
    }

    pub fn control(&self) -> SourceWriteSession {
        SourceWriteSession::open_registered(
            &self.case,
            self.root.path(),
            &DataSourceId(self.source.source_id.clone()),
        )
        .unwrap()
    }

    pub fn replace_revision(&self) -> SourceRevisionRef {
        let control = self.control();
        let mut replacement = entry(0, None, false);
        replacement.data_source_id = DataSourceId(self.source.source_id.clone());
        replacement.size = Some(128);
        let digest = successor::replace_file(&control, &replacement);
        let (_, mut content) = SourceRevisionRepo::new(&self.case)
            .current(&self.source.case_id, &self.source.source_id)
            .unwrap();
        content.metadata_identity = Some(digest);
        content.logical_size += 64;
        SourceRevisionRepo::new(&self.case)
            .bind(&self.source.case_id, &self.source.source_id, &content, true)
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(persistence_source::runtime::close_case_source_stores(self.root.path()).unwrap());
    }
}

pub fn seal(control: &SourceWriteSession, source: &str, attempt: &str) -> String {
    let store = control.open_store_for_write().unwrap().unwrap();
    let catalog = store::CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = catalog.read_snapshot();
    let mut hash = Sha256::new();
    let mut cursor = None;
    loop {
        let page = catalog
            .list_all(
                &snapshot,
                source,
                cursor.as_deref(),
                store::ScanDirection::Forward,
                512,
            )
            .unwrap();
        for record in page.records {
            hash.update(serde_json::to_vec(&record).unwrap());
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let digest = hex::encode(hash.finalize());
    store::replace_source_generation(&store, source, attempt, &digest).unwrap();
    let key =
        test_fixtures::encode_key("projection", &[test_fixtures::KeyPart::Text(source.into())])
            .unwrap();
    store
        .write_envelope(
            test_fixtures::KeyspaceName::Meta,
            key,
            &test_fixtures::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{source}"),
                source,
                1,
                digest.as_bytes().to_vec(),
            ),
            store::PersistMode::SyncAll,
        )
        .unwrap();
    digest
}

pub fn entry(index: usize, parent: Option<&str>, directory: bool) -> FileEntry {
    FileEntry {
        id: FileEntryId(format!("entry-{index:06}")),
        parent_id: parent.map(|id| FileEntryId(id.into())),
        data_source_id: DataSourceId("fixture-source".into()),
        path: format!("tree/item-{index:06}.dat"),
        name: format!("item-{index:06}.dat"),
        entry_type: if directory {
            EntryType::Directory
        } else {
            EntryType::File
        },
        size: (!directory).then_some(64),
        ext: (!directory).then(|| "dat".into()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: true,
        archive: false,
        unix_mode: Some(0o644),
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}

pub fn query(page_size: u32) -> NamespaceQuery {
    NamespaceQuery {
        filters: BTreeSet::new(),
        fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
        ordering: NamespaceOrdering::Native {
            ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
        },
        page_size,
        cursor: None,
    }
}
