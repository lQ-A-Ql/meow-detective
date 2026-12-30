use super::*;
use std::{sync::mpsc, time::Duration};

#[test]
fn native_finalization_retains_exclusive_session_until_durable_finish() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let session = database
        .begin_write_session(WriteSessionConfig::default())
        .unwrap();
    session
        .write_transaction(PersistMode::Buffer, |_| {
            assert!(matches!(
                database.ensure_regular_write(),
                Err(FjallStorageError::WriteSessionBusy)
            ));
            assert!(matches!(
                database.seal_immutable(0, || Ok(())),
                Err(FjallStorageError::WriteSessionBusy)
            ));
            Ok(vec![WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"complete".to_vec(),
                value: vec![1],
            }])
        })
        .unwrap();
    assert!(database.path().join(NATIVE_WRITE_INCOMPLETE_FILE).is_file());
    assert!(matches!(
        database.write_batch(&[], PersistMode::Buffer),
        Err(FjallStorageError::WriteSessionBusy)
    ));
    session.finish().unwrap();
    assert!(!database.path().join(NATIVE_WRITE_INCOMPLETE_FILE).exists());
    assert_eq!(
        database
            .read_snapshot()
            .get(KeyspaceName::Meta, b"complete")
            .unwrap(),
        Some(vec![1])
    );
    database.seal_immutable(0, || Ok(())).unwrap();
}

#[test]
fn failed_finalization_cannot_finish_or_reopen_as_complete() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let mut session = database
        .begin_write_session(WriteSessionConfig::default())
        .unwrap();
    assert!(session
        .write_streamed(PersistMode::Buffer, |_, writer| {
            writer.put(KeyspaceName::Meta, b"partial".to_vec(), vec![1])?;
            Err(FjallStorageError::Cancelled)
        })
        .is_err());
    assert!(matches!(
        session.finish(),
        Err(FjallStorageError::WriteSessionFailed)
    ));
    assert!(database
        .read_snapshot()
        .get(KeyspaceName::Meta, b"partial")
        .unwrap()
        .is_none());
    drop(database);
    assert!(matches!(
        SourceDatabase::open(directory.path(), DatabaseConfig::default()),
        Err(FjallStorageError::WriteSessionFailed)
    ));
}

#[test]
fn four_transaction_planners_run_concurrently() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let (entered, ready) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut starts = Vec::new();
        let mut workers = Vec::new();
        for worker in 0..4 {
            let (start, release) = mpsc::channel();
            starts.push(start);
            let database = &database;
            let entered = entered.clone();
            workers.push(scope.spawn(move || {
                database.write_transaction(PersistMode::Buffer, |view| {
                    assert!(view.get(KeyspaceName::Meta, &[worker]).unwrap().is_none());
                    entered.send(()).unwrap();
                    release.recv_timeout(Duration::from_secs(5)).unwrap();
                    Ok(vec![WriteAction::Put {
                        keyspace: KeyspaceName::Meta,
                        key: vec![worker],
                        value: vec![worker],
                    }])
                })
            }));
        }
        for _ in 0..4 {
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        for start in starts {
            start.send(()).unwrap();
        }
        for worker in workers {
            worker.join().unwrap().unwrap();
        }
    });
    let snapshot = database.read_handle().read_snapshot();
    for worker in 0..4 {
        assert_eq!(
            snapshot.get(KeyspaceName::Meta, &[worker]).unwrap(),
            Some(vec![worker])
        );
    }
}

#[test]
fn concurrent_read_modify_write_returns_a_conflict_without_losing_updates() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    database
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"count".to_vec(),
                value: vec![0],
            }],
            PersistMode::Buffer,
        )
        .unwrap();
    let (entered, ready) = mpsc::channel();
    let results = std::thread::scope(|scope| {
        let mut starts = Vec::new();
        let mut workers = Vec::new();
        for _ in 0..2 {
            let (start, release) = mpsc::channel();
            starts.push(start);
            let database = &database;
            let entered = entered.clone();
            workers.push(scope.spawn(move || {
                database.write_transaction(PersistMode::Buffer, |view| {
                    let previous = view.get(KeyspaceName::Meta, b"count")?.unwrap()[0];
                    entered.send(()).unwrap();
                    release.recv_timeout(Duration::from_secs(5)).unwrap();
                    Ok(vec![WriteAction::Put {
                        keyspace: KeyspaceName::Meta,
                        key: b"count".to_vec(),
                        value: vec![previous + 1],
                    }])
                })
            }));
        }
        for _ in 0..2 {
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        for start in starts {
            start.send(()).unwrap();
        }
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Err(FjallStorageError::WriteConflict)))
            .count(),
        1
    );
    assert_eq!(
        database
            .read_snapshot()
            .get(KeyspaceName::Meta, b"count")
            .unwrap(),
        Some(vec![1])
    );
}

#[test]
fn a_range_read_conflicts_with_a_concurrent_insert_in_the_range() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let (entered, ready) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    std::thread::scope(|scope| {
        let database = &database;
        let worker = scope.spawn(move || {
            database.write_transaction(PersistMode::Buffer, |view| {
                let entries =
                    view.prefix(KeyspaceName::Meta, b"input/", crate::ScanDirection::Forward)?;
                assert!(entries.is_empty());
                entered.send(()).unwrap();
                proceed.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(vec![WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key: b"result".to_vec(),
                    value: b"empty".to_vec(),
                }])
            })
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        database
            .write_batch_independent(
                &[WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key: b"input/new".to_vec(),
                    value: vec![1],
                }],
                PersistMode::Buffer,
            )
            .unwrap();
        release.send(()).unwrap();
        assert!(matches!(
            worker.join().unwrap(),
            Err(FjallStorageError::WriteConflict)
        ));
    });
    assert!(database
        .read_snapshot()
        .get(KeyspaceName::Meta, b"result")
        .unwrap()
        .is_none());
}

#[test]
fn retained_transaction_conflicts_after_ten_thousand_later_commits() {
    use fjall::Readable;

    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/transaction-history");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let keyspace = database.inner.keyspaces.get(&KeyspaceName::Meta).unwrap();
    let mut retained = database.inner.engine.write_tx().unwrap();
    assert!(retained.get(keyspace, b"input").unwrap().is_none());
    for ordinal in 0u64..10_000 {
        database
            .write_batch(
                &[WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key: b"input".to_vec(),
                    value: ordinal.to_be_bytes().to_vec(),
                }],
                PersistMode::Buffer,
            )
            .unwrap();
    }
    assert!(retained.get(keyspace, b"input").unwrap().is_none());
    retained.insert(keyspace, b"result", b"outdated");
    assert!(retained.commit().unwrap().is_err());
    let snapshot = database.read_snapshot();
    assert_eq!(
        snapshot.get(KeyspaceName::Meta, b"input").unwrap(),
        Some(9_999u64.to_be_bytes().to_vec())
    );
    assert!(snapshot
        .get(KeyspaceName::Meta, b"result")
        .unwrap()
        .is_none());
}

#[test]
fn meta_snapshot_waits_for_the_epoch_of_a_visible_commit() {
    let directory = tempfile::tempdir().unwrap();
    let db = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let (started, attempt) = mpsc::channel();
    let (done, result) = mpsc::channel();
    std::thread::scope(|scope| {
        db.inner
            .commit_with_meta_epoch(true, || {
                let mut batch = db.inner.engine.batch();
                batch.insert(&db.inner.keyspaces[&KeyspaceName::Meta], b"version", [1]);
                batch.commit()?;
                let reader = db.clone();
                scope.spawn(move || {
                    started.send(()).unwrap();
                    let (epoch, snapshot) = reader.read_meta_snapshot();
                    let value = snapshot.get(KeyspaceName::Meta, b"version").unwrap();
                    done.send((epoch, value)).unwrap();
                });
                attempt.recv_timeout(Duration::from_secs(5)).unwrap();
                assert_eq!(
                    result.recv_timeout(Duration::from_millis(100)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(
            result.recv_timeout(Duration::from_secs(5)).unwrap(),
            (1, Some(vec![1]))
        );
    });
}

#[test]
fn drain_append_only_meta_batch_preserves_meta_mutation_epoch_and_rejects_invalid_actions() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    assert_eq!(database.meta_mutation_epoch(), 0);
    let visible_before = database.visible_sequence();

    let mut allowed = vec![WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: b"archive/fresh/1".to_vec(),
        value: b"payload".to_vec(),
    }];
    database
        .drain_append_only_meta_batch(&mut allowed, PersistMode::Buffer, |key| {
            key.starts_with(b"archive/fresh/")
        })
        .unwrap();
    assert!(allowed.is_empty());
    assert!(database.visible_sequence() > visible_before);
    assert_eq!(database.meta_mutation_epoch(), 0);
    assert_eq!(
        database
            .read_snapshot()
            .get(KeyspaceName::Meta, b"archive/fresh/1")
            .unwrap(),
        Some(b"payload".to_vec())
    );

    let mut delete_action = vec![WriteAction::Delete {
        keyspace: KeyspaceName::Meta,
        key: b"archive/fresh/1".to_vec(),
    }];
    assert!(database
        .drain_append_only_meta_batch(&mut delete_action, PersistMode::Buffer, |_| true)
        .is_err());
    assert_eq!(delete_action.len(), 1);

    let mut disallowed_key = vec![WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: b"archive/other/1".to_vec(),
        value: b"x".to_vec(),
    }];
    assert!(database
        .drain_append_only_meta_batch(&mut disallowed_key, PersistMode::Buffer, |key| {
            key.starts_with(b"archive/fresh/")
        })
        .is_err());
    assert_eq!(disallowed_key.len(), 1);

    let mut wrong_keyspace = vec![WriteAction::Put {
        keyspace: KeyspaceName::CatalogRecords,
        key: b"archive/fresh/2".to_vec(),
        value: b"x".to_vec(),
    }];
    assert!(database
        .drain_append_only_meta_batch(&mut wrong_keyspace, PersistMode::Buffer, |_| true)
        .is_err());
    assert_eq!(wrong_keyspace.len(), 1);
    assert_eq!(database.meta_mutation_epoch(), 0);

    database
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"other".to_vec(),
                value: b"1".to_vec(),
            }],
            PersistMode::Buffer,
        )
        .unwrap();
    assert_eq!(database.meta_mutation_epoch(), 1);

    database
        .write_batch_independent(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"other2".to_vec(),
                value: b"2".to_vec(),
            }],
            PersistMode::Buffer,
        )
        .unwrap();
    assert_eq!(database.meta_mutation_epoch(), 2);

    let mut independent_delete = vec![WriteAction::Delete {
        keyspace: KeyspaceName::Meta,
        key: b"other2".to_vec(),
    }];
    database
        .drain_write_batch_independent(&mut independent_delete, PersistMode::Buffer)
        .unwrap();
    assert_eq!(database.meta_mutation_epoch(), 3);
}
