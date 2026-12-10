use super::*;
use crate::publication::analysis_gc::{
    has_pending_analysis_gc, reclaim_analysis_generations,
    tests::{fixture, old_generation},
};
use std::{sync::mpsc, time::Duration};

#[test]
fn concurrent_reclamation_keeps_one_intent_owner_after_quarantine_removal() {
    let (_root, directory, source) = fixture();
    let old = old_generation(&source);
    let guard = crate::control::connections::try_begin_generation_gc(&directory)
        .unwrap()
        .unwrap();
    let intent = stage(
        &guard,
        &directory,
        source.database().path(),
        &old,
        &DataSourceId("source".into()),
        &HashSet::new(),
    )
    .unwrap()
    .unwrap();
    let quarantine_path = intent.quarantine(&directory);
    let intent_path = intent.path.clone();
    let removal = prepare_removal(
        &guard,
        &directory,
        source.database().path(),
        intent,
        &HashSet::new(),
    )
    .unwrap()
    .unwrap();
    drop(guard);
    let (removed_sender, removed_receiver) = mpsc::channel();
    let (finish_sender, finish_receiver) = mpsc::channel();
    std::thread::scope(|threads| {
        let worker = threads.spawn(move || {
            let PreparedRemoval { intent, quarantine } = removal;
            let (quarantine, _closed) = quarantine.unwrap();
            assert!(intent.matches(&quarantine).unwrap());
            std::fs::remove_dir_all(&quarantine).unwrap();
            removed_sender.send(()).unwrap();
            finish_receiver
                .recv_timeout(Duration::from_secs(30))
                .unwrap();
            intent::finish(intent).unwrap();
        });
        removed_receiver
            .recv_timeout(Duration::from_secs(30))
            .unwrap();
        assert!(!quarantine_path.exists());
        assert!(intent_path.is_file());
        let competing = reclaim_analysis_generations(&directory).unwrap().unwrap();
        assert_eq!(competing.removed, 0);
        assert!(competing.pending);
        assert!(has_pending_analysis_gc(&directory).unwrap());
        let connection =
            crate::control::opening::open_source_database_read_only(&directory.join("source.db"))
                .unwrap();
        assert_eq!(
            crate::control::generation::generation_name(&connection).unwrap(),
            "source.fjall"
        );
        finish_sender.send(()).unwrap();
        worker.join().unwrap();
        assert!(!intent_path.exists());
        assert_eq!(
            crate::control::generation::generation_name(&connection).unwrap(),
            "source.fjall"
        );
        drop(connection);
    });
    let completed = reclaim_analysis_generations(&directory).unwrap().unwrap();
    assert_eq!(completed.removed, 0);
    assert!(!completed.pending);
    assert!(!has_pending_analysis_gc(&directory).unwrap());
    assert!(source.database().path().is_dir());
}
