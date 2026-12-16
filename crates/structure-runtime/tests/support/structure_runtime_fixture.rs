#[path = "structure_case_fixture.rs"]
mod case;

pub use case::Fixture;

#[path = "structure_runtime_request.rs"]
mod request;

use std::sync::atomic::AtomicBool;

use chrono::Utc;
use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent},
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

impl Fixture {
    pub fn source(&self, id: &str, bytes: &[u8]) -> SourceCaptureRef {
        let path = self.root.path().join(format!("{id}.raw"));
        std::fs::write(&path, bytes).unwrap();
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: DataSourceKind::Raw,
            source_path: path,
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(id, None, None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&self.connection)
            .insert_with_storage(&self.case_id, &source, &storage)
            .unwrap();
        let control =
            persistence_source::control::open_source_db(self.root.path(), &source.id).unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&self.case_id, &source)
            .unwrap();
        let content = evidence_access::source_runtime::content::capture(
            &source.source_path,
            &source.kind,
            &AtomicBool::new(false),
        )
        .unwrap();
        let acquisition = AcquisitionId::new(format!("capture:{id}")).unwrap();
        let reference = SourceRevisionRepo::new(&self.connection)
            .bind(
                &self.case_id.0,
                id,
                &SourceRevisionContent::observed(
                    acquisition.clone(),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )
            .unwrap();
        evidence_access::source_runtime::content::persist_registered_content(
            &control, &reference, &content,
        )
        .unwrap();
        let store = persistence_source::runtime::open_store_for_write(&control)
            .unwrap()
            .unwrap();
        persistence_source::store::replace_source_generation(
            &store,
            id,
            "import",
            &domain::structure::canonical_identity_digest("fixture-source-metadata-v1", &content)
                .unwrap(),
        )
        .unwrap();
        let key = persistence_source::store::test_fixtures::encode_key(
            "projection",
            &[persistence_source::store::test_fixtures::KeyPart::Text(
                id.into(),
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
                    format!("projection:{id}"),
                    id,
                    1,
                    id.as_bytes().to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        SourceCaptureRef::new(reference, acquisition).unwrap()
    }
}
