use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use domain::structure::{AcquisitionId, SourceRevisionContent};
use persistence_sqlite::{
    repositories::{datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo},
    test_fixtures::concurrency::on_next_source_revision_read,
    CaseReadSession, CaseWriteSession,
};
use sha2::{Digest, Sha256};

use super::registered_case::RegisteredCase;

pub fn replace_before_revision_query(
    fixture: &RegisteredCase,
    reader: &mut CaseReadSession,
) -> Arc<AtomicBool> {
    let mut writer = CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let mut replacement = fixture.source.clone();
    replacement.source_path = fixture.root.path().join("replacement.raw");
    let bytes = vec![0x87; 1024];
    std::fs::write(&replacement.source_path, &bytes).unwrap();
    let content = evidence_access::source_runtime::content::capture(
        &replacement.source_path,
        &replacement.kind,
        &AtomicBool::new(false),
    )
    .unwrap();
    let revision = SourceRevisionContent::captured(
        AcquisitionId(format!("replacement:{}", uuid::Uuid::new_v4())),
        bytes.len() as u64,
        Some(content.metadata_identity()),
        hex::encode(Sha256::digest(&bytes)),
    );
    let case = fixture.case.clone();
    let root = fixture.root.path().to_path_buf();
    let completed = Arc::new(AtomicBool::new(false));
    let publication = completed.clone();
    on_next_source_revision_read(reader, move || {
        writer
            .with_immediate_tx(|transaction| {
                DataSourceRepo::new(transaction).replace_source_path(
                    &case,
                    &replacement.id,
                    &replacement.source_path,
                )?;
                let reference = SourceRevisionRepo::new(transaction).bind(
                    &case.0,
                    &replacement.id.0,
                    &revision,
                    true,
                )?;
                let control =
                    persistence_source::SourceWriteSession::open_or_create(&root, &replacement.id)?;
                persistence_source::repositories::datasource_repo::DataSourceRepo::new(&control)
                    .upsert_source_local_metadata(&case, &replacement)?;
                evidence_access::source_runtime::content::persist_registered_content(
                    &control, &reference, &content,
                )
                .unwrap();
                Ok::<_, persistence_sqlite::DbError>(())
            })
            .unwrap();
        publication.store(true, Ordering::Release);
    })
    .unwrap();
    completed
}
