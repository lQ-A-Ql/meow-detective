use std::{sync::mpsc, thread, time::Duration};

use persistence_source::SourceReadAccess;

use super::*;

#[test]
fn search_publication_selects_its_generation_after_the_sqlite_writer_is_acquired() {
    let (mut fixture, _) = projection();
    let mut source = persistence_source::SourceWriteSession::open_or_create(
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let original = source.require_store().unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut staged = analysis_core::analysis_service::stage_source_generation(
        &source,
        &fixture.source.id.0,
        &cancel,
    )
    .unwrap();
    let expected = staged.name().to_owned();
    let request = fixture.request(
        crate::native_processing_service::NativeProcessingKind::Search,
        crate::import_analysis::ImportAnalysisMode::MetadataOnly,
    );
    let scope = request.scope.clone();
    let capture = request.capture.source.clone();
    drop(request);
    let input = super::super::input_revision(&source).unwrap();
    let database = source.database_path().unwrap();
    let index = fixture.case_root.join("index");
    let (publication, worker, completion) = source
        .with_immediate_tx(|transaction| {
            let (entered, writer_entered) = mpsc::channel();
            let (finished, completion) = mpsc::channel();
            let worker = thread::spawn(move || {
                let mut writer =
                    persistence_source::SourceWriteSession::open_existing_at_path(&database)
                        .unwrap();
                entered.send(()).unwrap();
                let result = super::super::publish_with_writer(
                    &mut writer,
                    &scope,
                    &index,
                    &input,
                    "published-after-generation-change",
                    5,
                );
                finished.send(result).unwrap();
            });
            writer_entered
                .recv_timeout(Duration::from_secs(30))
                .unwrap();
            assert!(matches!(
                completion.recv_timeout(Duration::from_millis(25)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            let publication = staged.bind(transaction).unwrap();
            Ok::<_, analysis_core::analysis_service::AnalysisServiceError>((
                publication,
                worker,
                completion,
            ))
        })
        .unwrap();
    drop(publication);
    staged.commit();
    completion
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    worker.join().unwrap();
    assert_eq!(
        persistence_source::control::generation::generation_name(&source).unwrap(),
        expected
    );
    let current = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    let marker = current
        .search_projection_marker(&current.snapshot(), &fixture.source.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(marker.generation, "published-after-generation-change");
    assert_eq!(marker.catalog_generation.source_revision(), &capture);
    let key = persistence_source::store::test_fixtures::encode_key(
        "search",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            fixture.source.id.0.clone(),
        )],
    )
    .unwrap();
    assert!(original
        .database()
        .read_snapshot()
        .get(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            &key
        )
        .unwrap()
        .is_none());
}
