use std::{sync::Arc, thread};

use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::WriteAction;

use super::*;
use crate::analysis_service::extraction::{
    output_persistence::commit_analysis_control, state::ExtractionState,
};
use crate::analysis_service::AnalysisServiceError;

#[test]
fn publication_rejects_same_generation_metadata_updates_deletions_and_insertions() {
    for change in ["update", "delete", "insert"] {
        let (_root, mut connection, source) = setup();
        let key = encode_key("search", &[KeyPart::Text("source-1".into())]).unwrap();
        source
            .write_raw(
                KeyspaceName::Meta,
                key.clone(),
                b"original published index".to_vec(),
                PersistMode::SyncAll,
            )
            .unwrap();
        let source_path = source.database().path().to_owned();
        let cancel = AtomicBool::new(false);
        let generation =
            super::super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
        let staged = generation.seal(&cancel, |_, _| {}).unwrap();
        let staged_path = staged.source_store().database().path().to_owned();
        let new_key = encode_key("partition.runtime", &[KeyPart::Text("source-1".into())]).unwrap();
        let expected_key = if change == "insert" {
            new_key.clone()
        } else {
            key.clone()
        };
        let writer = source.clone();
        thread::spawn(move || {
            let action = match change {
                "update" => WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key,
                    value: b"new published index".to_vec(),
                },
                "delete" => WriteAction::Delete {
                    keyspace: KeyspaceName::Meta,
                    key,
                },
                "insert" => WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key: new_key,
                    value: b"new independent metadata".to_vec(),
                },
                _ => unreachable!(),
            };
            writer
                .database()
                .write_batch(&[action], PersistMode::SyncAll)
                .unwrap();
        })
        .join()
        .unwrap();
        let mut state = ExtractionState::new(&[]);
        assert!(matches!(
            commit_analysis_control(&mut connection, &mut state, staged),
            Err(AnalysisServiceError::InvalidInput(_))
        ));
        let current = persistence_source::runtime::require_source_store(&connection).unwrap();
        assert_eq!(current.path(), source_path);
        let value = current
            .read_snapshot()
            .get(KeyspaceName::Meta, &expected_key)
            .unwrap();
        match change {
            "update" => assert_eq!(value.as_deref(), Some(b"new published index".as_slice())),
            "delete" => assert!(value.is_none()),
            "insert" => assert_eq!(
                value.as_deref(),
                Some(b"new independent metadata".as_slice())
            ),
            _ => unreachable!(),
        }
        assert!(
            persistence_source::publication::case_projection_requested(&connection)
                .unwrap()
                .is_none()
        );
        assert!(!staged_path.exists());
    }
}

#[test]
fn publication_keeps_the_metadata_fence_through_the_control_transaction() {
    let (_root, mut connection, _source) = setup();
    let cancel = AtomicBool::new(false);
    let generation =
        super::super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation
        .write_batch(
            &[artifact("actual-output", "object", "linux.web.current")],
            &[],
        )
        .unwrap();
    let staged = generation.seal(&cancel, |_, _| {}).unwrap();
    let expected = staged.name().to_owned();
    commit_analysis_control(&mut connection, &mut ExtractionState::new(&[]), staged).unwrap();
    assert_eq!(
        persistence_source::control::generation_name(&connection).unwrap(),
        expected
    );
    assert_eq!(
        persistence_source::publication::case_projection_requested(&connection)
            .unwrap()
            .as_deref(),
        Some(expected.as_str())
    );
    assert!(ArtifactRepo::new(&connection)
        .find_by_id("actual-output")
        .unwrap()
        .is_some());
}

#[test]
fn a_real_metadata_writer_waits_for_the_final_sqlite_and_fjall_publication_guards() {
    use std::sync::{mpsc, Barrier};
    use std::time::Duration;

    let (_root, mut connection, source) = setup();
    let cancel = AtomicBool::new(false);
    let generation =
        super::super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    let mut staged = generation.seal(&cancel, |_, _| {}).unwrap();
    let (publication, completion, writer) = connection
        .with_immediate_tx(|transaction| {
            let publication = staged.bind(transaction)?;
            let entered = Arc::new(Barrier::new(2));
            let writer_entered = entered.clone();
            let (finished, completion) = mpsc::channel();
            let writer = thread::spawn(move || {
                writer_entered.wait();
                source
                    .write_raw(
                        KeyspaceName::Meta,
                        encode_key("search", &[KeyPart::Text("source-1".into())]).unwrap(),
                        b"actual concurrent metadata".to_vec(),
                        PersistMode::SyncAll,
                    )
                    .unwrap();
                finished.send(()).unwrap();
            });
            entered.wait();
            assert!(matches!(
                completion.recv_timeout(Duration::from_millis(25)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            Ok::<_, AnalysisServiceError>((publication, completion, writer))
        })
        .unwrap();
    assert!(matches!(
        completion.recv_timeout(Duration::from_millis(25)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    drop(publication);
    completion.recv_timeout(Duration::from_secs(30)).unwrap();
    writer.join().unwrap();
    staged.commit();
}

#[test]
fn sealed_generation_reuses_the_live_database_through_publication_and_counting() {
    let (_root, mut connection, _source) = setup();
    let cancel = AtomicBool::new(false);
    let generation =
        super::super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation
        .write_batch(
            &[artifact("retained-output", "object", "linux.web.current")],
            &[],
        )
        .unwrap();
    generation.rebuild_derived_metrics(&cancel, |_| {}).unwrap();
    let staged = generation.seal(&cancel, |_, _| {}).unwrap();
    let path = staged.source_store().database().path().to_owned();
    let mut state = ExtractionState::new(&[]);
    persistence_source::instrumentation::enable();
    persistence_source::instrumentation::reset();
    let published = commit_analysis_control(&mut connection, &mut state, staged).unwrap();
    let count = crate::analysis_service::extraction::output_persistence::output_artifact_count(
        &connection,
        &published.database().read_handle(),
    )
    .unwrap();
    let current = persistence_source::runtime::require_source_store(&connection).unwrap();
    let counters = persistence_source::instrumentation::snapshot();
    persistence_source::instrumentation::disable();
    assert_eq!(counters.database_opens, 0);
    assert_eq!(count, 2);
    assert_eq!(ArtifactRepo::new(&connection).count().unwrap(), 2);
    assert_eq!(current.path(), path);
    assert_eq!(
        state
            .into_dto(count, "2026-12-13T00:00:00Z".into())
            .artifact_count,
        2
    );
}
