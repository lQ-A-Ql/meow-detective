use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::{AcquisitionId, SourceRevisionContent, SourceRevisionRef},
    CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType,
    FileEntry, FileEntryId,
};
use persistence_source::{
    control, repositories::FileRepo, store, test_fixtures, SourceWriteSession,
};
use persistence_sqlite::{
    repositories::{
        CaseRepo, DataSourceRepo, EvidenceDigestRecord, EvidenceDigestRepo, SourceRevisionRepo,
    },
    CaseReadSession, CaseWriteSession,
};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, sync::atomic::AtomicBool};

pub const OLD_BYTES: &[u8] = b"generation one payload";
pub const NEW_BYTES: &[u8] = b"generation two distinct existing payload";

pub struct Fixture {
    pub conn: CaseWriteSession,
    pub root: tempfile::TempDir,
    pub case: CaseId,
    pub source: SourceRevisionRef,
    pub global: String,
    old: FileEntry,
    new: FileEntry,
}

#[derive(Clone)]
pub struct Successor {
    pub root: PathBuf,
    pub source: DataSourceId,
    pub parent: String,
    pub name: String,
    pub fingerprint: String,
    pub value: String,
}

impl Fixture {
    pub fn new() -> Self {
        let workspace =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-digest-result-scope");
        std::fs::create_dir_all(&workspace).unwrap();
        let root = tempfile::tempdir_in(workspace).unwrap();
        std::fs::create_dir_all(root.path().join("artifacts/objects")).unwrap();
        let evidence = root.path().join("evidence");
        std::fs::create_dir(&evidence).unwrap();
        std::fs::write(evidence.join("old.txt"), OLD_BYTES).unwrap();
        std::fs::write(evidence.join("new.txt"), NEW_BYTES).unwrap();
        let conn = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        conn.run_migrations().unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&conn)
            .create(&CaseMeta {
                id: case.clone(),
                name: "Digest scope".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            })
            .unwrap();
        let source_id = DataSourceId(uuid::Uuid::new_v4().to_string());
        let data_source = DataSource {
            id: source_id.clone(),
            name: "Logical files".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: evidence,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = control::source_storage(&source_id.0, Some("linux"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&conn)
            .insert_with_storage(&case, &data_source, &storage)
            .unwrap();
        let control = SourceWriteSession::open_or_create(root.path(), &source_id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&case, &data_source)
            .unwrap();
        let old = entry(&source_id, "old.txt", OLD_BYTES.len());
        let new = entry(&source_id, "new.txt", NEW_BYTES.len());
        FileRepo::new(&control)
            .insert_batch_unchecked(std::slice::from_ref(&old))
            .unwrap();
        let store = control.open_store_for_write().unwrap().unwrap();
        let digest = projection(&store, &source_id.0);
        store::replace_source_generation(&store, &source_id.0, "initial", &digest).unwrap();
        let source = SourceRevisionRepo::new(&conn)
            .bind(
                &case.0,
                &source_id.0,
                &SourceRevisionContent::observed(
                    AcquisitionId(format!("capture:{}", source_id.0)),
                    OLD_BYTES.len() as u64,
                    Some(digest),
                ),
                true,
            )
            .unwrap();
        let global = control::GlobalFileId::new(source_id, old.id.clone())
            .encode()
            .0;
        Self {
            conn,
            root,
            case,
            source,
            global,
            old,
            new,
        }
    }

    pub fn reader(&self) -> CaseReadSession {
        CaseReadSession::open(&self.root.path().join("app.db")).unwrap()
    }

    pub fn child_path(&self) -> PathBuf {
        self.root.path().join("evidence").join(&self.old.path)
    }

    pub fn calculate_file_digest(&mut self) -> domain::evidence_task::EvidenceDigest {
        crate::digest_service::calculate_with_scope(
            &mut self.conn,
            self.root.path(),
            &self.case,
            domain::evidence_task::DigestScope::File,
            domain::evidence_task::DigestAlgorithm::Sha256,
            crate::digest_service::DigestTarget {
                data_source_id: Some(&self.source.source_id),
                file_id: Some(&self.global),
                partition_index: None,
            },
            crate::digest_service::DigestExecution {
                cancelled: &std::sync::atomic::AtomicBool::new(false),
                progress: &|_, _| {},
            },
            None,
        )
        .unwrap()
    }

    pub fn file_ref(&self) -> EvidenceRef {
        let scope =
            source_kernel::source_runtime::SourceReadScope::acquire(self.root.path(), &self.source)
                .unwrap();
        EvidenceRef::file(
            GenerationRef::new(self.source.clone(), scope.generation_identity()).unwrap(),
            self.old.id.clone(),
        )
        .unwrap()
    }

    pub fn file_fingerprint(&self) -> String {
        crate::digest_service::identity::snapshot(
            &self.conn,
            self.root.path(),
            &self.case,
            &crate::digest_service::DigestTarget {
                data_source_id: Some(&self.source.source_id),
                file_id: Some(&self.global),
                partition_index: None,
            },
        )
        .unwrap()
        .revision
    }

    pub fn source_fingerprint(&self) -> String {
        crate::digest_service::identity::snapshot(
            &self.conn,
            self.root.path(),
            &self.case,
            &crate::digest_service::DigestTarget {
                data_source_id: Some(&self.source.source_id),
                file_id: None,
                partition_index: None,
            },
        )
        .unwrap()
        .revision
    }

    pub fn record(
        &self,
        file: bool,
        algorithm: &str,
        fingerprint: &str,
        value: &str,
    ) -> EvidenceDigestRecord {
        EvidenceDigestRecord {
            case_id: self.case.0.clone(),
            scope: if file { "File" } else { "ContainerSet" }.into(),
            algorithm: algorithm.into(),
            data_source_id: Some(self.source.source_id.clone()),
            file_id: file.then(|| self.global.clone()),
            partition_index: None,
            value: value.into(),
            byte_length: OLD_BYTES.len() as u64,
            status: "completed".into(),
            source_revision: fingerprint.into(),
        }
    }

    pub fn save(&self, record: &EvidenceDigestRecord) {
        EvidenceDigestRepo::new(&self.conn).upsert(record).unwrap();
    }

    pub fn successor(&self, changed: bool) -> Successor {
        let source_id = DataSourceId(self.source.source_id.clone());
        let control =
            SourceWriteSession::open_registered(&self.conn, self.root.path(), &source_id).unwrap();
        let parent = control.generation_name().unwrap();
        let source = control.require_store().unwrap();
        let name = format!("source.fjall.build.{}", uuid::Uuid::new_v4());
        let path = source.database().path().parent().unwrap().join(&name);
        let cancel = AtomicBool::new(false);
        if changed {
            let target = test_fixtures::clone_catalog_generation_with_control(
                &source,
                &source_id.0,
                path,
                Default::default(),
                &cancel,
                |_| {},
            )
            .unwrap();
            store::CatalogRecordStore::from_source_store(target.clone())
                .upsert(
                    &persistence_source::repositories::file_record(&self.new),
                    store::PersistMode::SyncAll,
                )
                .unwrap();
            let digest = projection(&target, &source_id.0);
            store::seal_source_generation_with_control(
                &target,
                &source_id.0,
                &name,
                &digest,
                &cancel,
                |_, _| {},
            )
            .unwrap();
            store::pin_verified_immutable_catalog(&target, &source_id.0, &cancel).unwrap();
        } else {
            let (target, receipt) = test_fixtures::clone_verified_generation_with_control(
                &source,
                &source.database().read_snapshot(),
                &source_id.0,
                &path,
                Default::default(),
                &cancel,
                |_| {},
            )
            .unwrap();
            receipt.seal(&target, &name, &cancel).unwrap();
        }
        control::bind_generation_if_current(&control, &parent, &name).unwrap();
        let fingerprint = self.file_fingerprint();
        control::bind_generation_if_current(&control, &name, &parent).unwrap();
        Successor {
            root: self.root.path().to_path_buf(),
            source: source_id,
            parent,
            name,
            fingerprint,
            value: hex::encode(Sha256::digest(if changed { NEW_BYTES } else { OLD_BYTES })),
        }
    }
}

impl Successor {
    pub fn publish(&self, record: Option<&EvidenceDigestRecord>) {
        let writer = CaseWriteSession::open_existing(&self.root.join("app.db")).unwrap();
        let control =
            SourceWriteSession::open_registered(&writer, &self.root, &self.source).unwrap();
        control::bind_generation_if_current(&control, &self.parent, &self.name).unwrap();
        if let Some(record) = record {
            EvidenceDigestRepo::new(&writer).upsert(record).unwrap();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(persistence_source::runtime::close_case_source_stores(self.root.path()).unwrap());
    }
}

fn projection(store: &store::SourceStore, source: &str) -> String {
    let receipt = store
        .write_envelope(
            test_fixtures::KeyspaceName::Meta,
            test_fixtures::encode_key("projection", &[test_fixtures::KeyPart::Text(source.into())])
                .unwrap(),
            &test_fixtures::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{source}"),
                source,
                1,
                source.as_bytes().to_vec(),
            ),
            store::PersistMode::SyncAll,
        )
        .unwrap();
    hex::encode(receipt.batch_digest)
}

fn entry(source: &DataSourceId, path: &str, length: usize) -> FileEntry {
    FileEntry {
        id: FileEntryId("same-file".into()),
        parent_id: None,
        data_source_id: source.clone(),
        path: path.into(),
        name: path.into(),
        entry_type: EntryType::File,
        size: Some(length as u64),
        ext: Some("txt".into()),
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
