use super::evidence;
use std::path::PathBuf;

use chrono::Utc;
use domain::{
    structure::{AcquisitionId, SourceRevisionContent, SourceRevisionRef},
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    case_repo::CaseRepo, datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use sha2::{Digest, Sha256};

pub struct Fixture {
    pub root: tempfile::TempDir,
    pub conn: persistence_sqlite::CaseWriteSession,
    pub case_id: CaseId,
}

impl Fixture {
    pub fn new() -> Self {
        let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-registered-verification");
        std::fs::create_dir_all(&workspace).unwrap();
        let root = tempfile::tempdir_in(workspace).unwrap();
        std::fs::create_dir_all(root.path().join("artifacts/objects")).unwrap();
        let conn =
            persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db"))
                .unwrap();
        conn.run_migrations().unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&conn)
            .create(&domain::CaseMeta {
                id: case_id.clone(),
                name: "Range verification".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        Self {
            root,
            conn,
            case_id,
        }
    }

    pub fn source(
        &self,
        id: &str,
        bytes: &[u8],
        parents: &[SourceRevisionRef],
    ) -> SourceRevisionRef {
        let path = self.path(id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        self.register(id, DataSourceKind::Raw, path, bytes, parents)
    }

    pub(crate) fn register(
        &self,
        id: &str,
        kind: DataSourceKind,
        path: PathBuf,
        bytes: &[u8],
        parents: &[SourceRevisionRef],
    ) -> SourceRevisionRef {
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind,
            source_path: path,
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(id, Some("linux"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&self.conn)
            .insert_with_storage(&self.case_id, &source, &storage)
            .unwrap();
        let control =
            persistence_source::control::open_source_db(self.root.path(), &source.id).unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&self.case_id, &source)
            .unwrap();
        let revisions = SourceRevisionRepo::new(&self.conn);
        if !parents.is_empty() {
            revisions.bind_inputs(&self.case_id.0, id, parents).unwrap();
        }
        let content = evidence::source_runtime::content::capture(
            &source.source_path,
            &source.kind,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let reference = revisions
            .bind(
                &self.case_id.0,
                id,
                &SourceRevisionContent::captured(
                    AcquisitionId(format!("capture:{id}")),
                    bytes.len() as u64,
                    Some(content.metadata_identity()),
                    hex::encode(Sha256::digest(bytes)),
                ),
                true,
            )
            .unwrap();
        evidence::source_runtime::content::persist_registered_content(
            &control, &reference, &content,
        )
        .unwrap();
        seal(&control, id, "initial", &hex::encode(Sha256::digest(bytes)));
        reference
    }

    pub fn path(&self, source: &str) -> PathBuf {
        self.root
            .path()
            .join("evidence")
            .join(format!("{source}.raw"))
    }

    pub fn revise(&self, source: &SourceRevisionRef) {
        let repo = SourceRevisionRepo::new(&self.conn);
        let (_, mut content) = repo.current(&self.case_id.0, &source.source_id).unwrap();
        content.metadata_identity = Some(uuid::Uuid::new_v4().to_string());
        content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
        repo.bind(&self.case_id.0, &source.source_id, &content, true)
            .unwrap();
    }
}

pub fn bytes() -> Vec<u8> {
    (0..16_384).map(|index| (index % 251) as u8).collect()
}

pub fn seal(
    control: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source: &str,
    attempt: &str,
    digest: &str,
) {
    let store = persistence_source::runtime::open_store_for_write(control)
        .unwrap()
        .unwrap();
    persistence_source::store::replace_source_generation(&store, source, attempt, digest).unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            source.into(),
        )],
    )
    .unwrap();
    store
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
}
