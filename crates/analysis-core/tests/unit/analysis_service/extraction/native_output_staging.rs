use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::WriteAction;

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
        let (root, mut connection, source) = setup();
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
        assert!(matches!(
            connection.with_immediate_tx(|transaction| staged.bind(transaction)),
            Err(AnalysisServiceError::InvalidInput(_))
        ));
        let current = persistence_source::runtime::require_source_store(&connection).unwrap();
        assert_eq!(current.path(), source_path);
        let value = current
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
            persistence_source::publication::case_projection_requested(&connection)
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
    connection: &(impl SourceReadAccess + ?Sized),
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
