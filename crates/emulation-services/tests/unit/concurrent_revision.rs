use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use domain::structure::{AcquisitionId, SourceRevisionContent};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use sha2::{Digest, Sha256};

use super::registered_case::RegisteredCase;

pub fn replace_before_revision_query(fixture: &mut RegisteredCase) -> Arc<AtomicBool> {
    let writer = Arc::new(Mutex::new(
        persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap(),
    ));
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
    let mut started = false;
    let _ = fixture
        .connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            if !started
                && matches!(
                    context.action,
                    AuthAction::Read {
                        table_name: "source_revisions",
                        ..
                    }
                )
            {
                started = true;
                let writer = writer.lock().unwrap();
                let transaction = writer.unchecked_transaction().unwrap();
                transaction
                    .execute(
                        "UPDATE data_sources SET source_path=?1 WHERE id=?2",
                        rusqlite::params![
                            replacement.source_path.to_string_lossy(),
                            replacement.id.0,
                        ],
                    )
                    .unwrap();
                let reference = SourceRevisionRepo::new(&transaction)
                    .bind(&case.0, &replacement.id.0, &revision, true)
                    .unwrap();
                let control =
                    persistence_source::control::open_source_db(&root, &replacement.id).unwrap();
                DataSourceRepo::new(&control)
                    .upsert_source_local_metadata(&case, &replacement)
                    .unwrap();
                evidence_access::source_runtime::content::persist_registered_content(
                    &control, &reference, &content,
                )
                .unwrap();
                transaction.commit().unwrap();
                publication.store(true, Ordering::Release);
            }
            Authorization::Allow
        }));
    completed
}
