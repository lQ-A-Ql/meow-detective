use persistence_source::store::test_fixtures::{encode_key, KeyPart, KeyspaceName, WriteAction};

use super::*;
use crate::analysis_service::{
    stage_native_records, stage_source_generation, AnalysisServiceError, StagedSourceGeneration,
};

#[test]
fn public_source_generation_staging_rejects_current_metadata_changes_before_binding() {
    verify_publication(false);
}

#[test]
fn public_native_record_staging_rejects_current_metadata_changes_before_binding() {
    verify_publication(true);
}

fn verify_publication(records: bool) {
    for change in ["update", "delete", "insert"] {
        let (root, connection, source) = setup();
        let key = encode_key("search", &[KeyPart::Text("source-1".into())]).unwrap();
        source
            .write_raw(
                KeyspaceName::Meta,
                key.clone(),
                b"original index".to_vec(),
                PersistMode::SyncAll,
            )
            .unwrap();
        let staged = stage(&root, &connection, records);
        let staged_path = staged.source_store().database().path().to_owned();
        let source_path = source.database().path().to_owned();
        let changed = if change == "insert" {
            encode_key("partition.runtime", &[KeyPart::Text("source-1".into())]).unwrap()
        } else {
            key
        };
        let action = if change == "delete" {
            WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: changed.clone(),
            }
        } else {
            WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: changed.clone(),
                value: b"current independent publication".to_vec(),
            }
        };
        source
            .database()
            .write_batch(&[action], PersistMode::SyncAll)
            .unwrap();
        let transaction = rusqlite::Transaction::new_unchecked(
            &connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .unwrap();
        assert!(matches!(
            staged.bind(&transaction),
            Err(AnalysisServiceError::InvalidInput(_))
        ));
        drop(transaction);
        let current = persistence_source::runtime::require_source_store(&connection).unwrap();
        assert_eq!(current.database().path(), source_path);
        let value = current
            .database()
            .read_snapshot()
            .get(KeyspaceName::Meta, &changed)
            .unwrap();
        assert_eq!(
            value.as_deref(),
            if change == "delete" {
                None
            } else {
                Some(b"current independent publication".as_slice())
            }
        );
        assert!(
            persistence_source::publication::case_projection::requested(&connection)
                .unwrap()
                .is_none()
        );
        drop(current);
        drop(staged);
        assert!(!staged_path.exists());
    }
}

fn stage(
    root: &tempfile::TempDir,
    connection: &Connection,
    records: bool,
) -> StagedSourceGeneration {
    if records {
        stage_native_records(
            connection,
            &root.path().join("case"),
            "source-1",
            &[artifact("staged-record", "object", "linux.web.current")],
            &[],
        )
        .unwrap()
    } else {
        stage_source_generation(connection, "source-1", &AtomicBool::new(false)).unwrap()
    }
}
