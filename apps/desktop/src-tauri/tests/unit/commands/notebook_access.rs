use crate::state::{case_access::require_case, AppState};
use std::time::Duration;

#[tokio::test]
async fn notebook_access_pins_queued_work_and_reads_through_query_only() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/test-workspaces/notebook");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let active =
        app_services::case_service::create_case(directory.path(), "Notebook A", None).unwrap();
    let case_id = active.meta.id.0.clone();
    let state = AppState::default();
    state.set_test_case(Some(active));
    state.get_connection().unwrap();
    assert!(require_case(&state, "different-case").is_err());
    let expected = require_case(&state, &case_id).unwrap();
    let queued = super::write(state.clone(), expected, |connection, case, _| {
        app_services::notebook_service::create_entry(
            connection,
            case,
            "examiner",
            &domain::NotebookEntryType::Finding,
            "Queued note",
            "",
            &[],
            &domain::EntryStatus::Draft,
            None,
        )
        .map_err(transport::CommandError::from_typed_service_error)
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(25), state.case_transition())
            .await
            .is_err()
    );
    let entry = queued.await.unwrap();
    assert_eq!(entry.case_id, case_id);
    let expected = require_case(&state, &case_id).unwrap();
    let read_only = super::read(state.clone(), expected, |connection, case, _| {
        let query_only: u32 = connection
            .query_row("PRAGMA query_only", [], |row| row.get(0))
            .map_err(|error| {
                transport::CommandError::from_typed_service_error(
                    persistence_sqlite::DbError::from(error),
                )
            })?;
        let entries = app_services::notebook_service::list_entries(
            connection,
            case,
            &persistence_sqlite::repositories::notebook_repo::NotebookEntryFilters::default(),
            None,
        )
        .map_err(transport::CommandError::from_typed_service_error)?;
        Ok((query_only, entries.items))
    })
    .await
    .unwrap();
    assert_eq!(read_only.0, 1);
    assert_eq!(read_only.1[0].id, entry.id);
    assert!(state.case_transition().await.is_ok());
}
