use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use chrono::Utc;
use domain::{
    structure::{AcquisitionId, SourceRevisionContent, SourceRevisionRef},
    CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_source::store;
use persistence_source::test_fixtures;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::{CaseReadSession, CaseWriteSession};
use sha2::{Digest, Sha256};

pub struct RegisteredCase {
    pub connection: CaseReadSession,
    pub case: CaseId,
    pub source: DataSource,
    pub reference: SourceRevisionRef,
    pub root: tempfile::TempDir,
}

impl RegisteredCase {
    pub fn new(bytes: &[u8]) -> Self {
        Self::from_image(bytes, DataSourceKind::Raw, |path| {
            std::fs::write(path, bytes).unwrap();
        })
    }

    pub fn from_image(bytes: &[u8], kind: DataSourceKind, write_image: impl FnOnce(&Path)) -> Self {
        let workspace =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/mount-resources");
        std::fs::create_dir_all(&workspace).unwrap();
        let root = tempfile::tempdir_in(workspace).unwrap();
        std::fs::create_dir_all(root.path().join("artifacts/objects")).unwrap();
        let connection = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        connection.run_migrations().unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&connection)
            .create(&CaseMeta {
                id: case.clone(),
                name: "Mount resources".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        let path = root.path().join(format!("evidence.{kind}"));
        write_image(&path);
        let source = DataSource {
            id: DataSourceId(uuid::Uuid::new_v4().to_string()),
            name: "Registered image".into(),
            kind,
            source_path: path,
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage =
            persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&connection)
            .insert_with_storage(&case, &source, &storage)
            .unwrap();
        let control =
            persistence_source::SourceWriteSession::open_or_create(root.path(), &source.id)
                .unwrap();
        persistence_source::repositories::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&case, &source)
            .unwrap();
        let content = evidence_access::source_runtime::content::capture(
            &source.source_path,
            &source.kind,
            &AtomicBool::new(false),
        )
        .unwrap();
        let digest = hex::encode(Sha256::digest(bytes));
        let reference = SourceRevisionRepo::new(&connection)
            .bind(
                &case.0,
                &source.id.0,
                &SourceRevisionContent::captured(
                    AcquisitionId(format!("capture:{}", source.id.0)),
                    bytes.len() as u64,
                    Some(content.metadata_identity()),
                    digest.clone(),
                ),
                true,
            )
            .unwrap();
        evidence_access::source_runtime::content::persist_registered_content(
            &control, &reference, &content,
        )
        .unwrap();
        seal(&control, &source.id.0, &digest);
        let connection = CaseReadSession::open(&root.path().join("app.db")).unwrap();
        Self {
            connection,
            case,
            source,
            reference,
            root,
        }
    }

    pub fn replace_revision(&self) {
        let writer = CaseWriteSession::open_existing(&self.root.path().join("app.db")).unwrap();
        let revisions = SourceRevisionRepo::new(&writer);
        let (_, mut content) = revisions.current(&self.case.0, &self.source.id.0).unwrap();
        content.acquisition_id = AcquisitionId(format!("replacement:{}", uuid::Uuid::new_v4()));
        revisions
            .bind(&self.case.0, &self.source.id.0, &content, true)
            .unwrap();
    }
}

impl Drop for RegisteredCase {
    fn drop(&mut self) {
        persistence_source::runtime::close_case_source_stores(self.root.path()).unwrap();
    }
}

fn seal(control: &impl persistence_source::SourceWriteAccess, source: &str, digest: &str) {
    let store = persistence_source::runtime::open_store_for_write(control)
        .unwrap()
        .unwrap();
    let runtime =
        persistence_source::runtime::open_source_for_build(control, &DataSourceId(source.into()))
            .unwrap();
    runtime
        .partition_replace_by_source(source, &[], store::PersistMode::SyncAll)
        .unwrap();
    runtime.partition_projection_publish(source).unwrap();
    store::replace_source_generation(&store, source, "mount-fixture", digest).unwrap();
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
                source.as_bytes().to_vec(),
            ),
            store::PersistMode::SyncAll,
        )
        .unwrap();
}
