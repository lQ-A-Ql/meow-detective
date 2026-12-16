use std::{path::PathBuf, sync::atomic::AtomicBool};

use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use sha2::{Digest, Sha256};

pub struct RegisteredSource {
    pub active: source_kernel::active_case::ActiveCase,
    pub source: DataSource,
    pub reference: domain::structure::SourceRevisionRef,
    pub _root: tempfile::TempDir,
}

impl RegisteredSource {
    pub fn new(bytes: &[u8]) -> Self {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.codex-tmp/emulation-provenance");
        std::fs::create_dir_all(&directory).unwrap();
        let root = tempfile::tempdir_in(directory).unwrap();
        let active = app_services::case_service::create_case(
            &root.path().join("cases"),
            "Emulation binding",
            None,
        )
        .unwrap();
        let path = root.path().join("source.raw");
        std::fs::write(&path, bytes).unwrap();
        let source = DataSource {
            id: DataSourceId(uuid::Uuid::new_v4().to_string()),
            name: "Registered media".into(),
            kind: DataSourceKind::Raw,
            source_path: path,
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let connection = active.write_session().unwrap();
        let mut storage =
            persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&*connection)
            .insert_with_storage(&active.meta.id, &source, &storage)
            .unwrap();
        let control =
            persistence_source::SourceWriteSession::open_or_create(&active.case_root, &source.id)
                .unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&active.meta.id, &source)
            .unwrap();
        let content = evidence_access::source_runtime::content::capture(
            &source.source_path,
            &source.kind,
            &AtomicBool::new(false),
        )
        .unwrap();
        let digest = hex::encode(Sha256::digest(bytes));
        let reference = SourceRevisionRepo::new(&*connection)
            .bind(
                &active.meta.id.0,
                &source.id.0,
                &domain::structure::SourceRevisionContent::captured(
                    domain::structure::AcquisitionId(format!("capture:{}", source.id.0)),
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
        let store = control.open_store_for_write().unwrap().unwrap();
        let runtime =
            persistence_source::runtime::open_source_for_build(&control, &source.id).unwrap();
        runtime
            .partition_replace_by_source(
                &source.id.0,
                &[],
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        runtime.partition_projection_publish(&source.id.0).unwrap();
        persistence_source::store::replace_source_generation(
            &store,
            &source.id.0,
            "emulation-provenance",
            &digest,
        )
        .unwrap();
        let key = persistence_source::store::test_fixtures::encode_key(
            "projection",
            &[persistence_source::store::test_fixtures::KeyPart::Text(
                source.id.0.clone(),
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
                    format!("projection:{}", source.id.0),
                    &source.id.0,
                    1,
                    source.id.0.as_bytes().to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        drop(runtime);
        drop(store);
        drop(control);
        drop(connection);
        Self {
            active,
            source,
            reference,
            _root: root,
        }
    }

    pub fn resources(
        &self,
        recovery: bool,
    ) -> emulation_services::emulation_plan::PreparedEmulationResources {
        let mut connection =
            persistence_sqlite::CaseReadSession::open(&self.active.db_path()).unwrap();
        emulation_services::emulation_plan::EmulationService::new(
            &mut connection,
            &self.active.case_root,
            &self.active.meta.id,
        )
        .prepare(&self.source.id, recovery)
        .unwrap()
    }
}
