use domain::{CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_sqlite::repositories::{
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    processing_phase_repo::{
        DataSourceProcessingPhaseRepo, ProcessingPhase, ProcessingPhaseClaim,
        ProcessingPhaseCompletion, ProcessingPhaseTransition,
    },
};
use std::path::PathBuf;

use super::get_data_source_processing_summary;

fn insert_derived_source(connection: &rusqlite::Connection) -> DataSourceId {
    persistence_sqlite::runner::run_all(connection).expect("run case migrations");
    let case_id = CaseId("processing-phase-case".to_string());
    connection
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at)
             VALUES (?1, 'Processing Test', datetime('now'), datetime('now'))",
            [&case_id.0],
        )
        .expect("insert case");
    let source = DataSource {
        id: DataSourceId("processing-phase-source".to_string()),
        name: "Derived VM".to_string(),
        kind: DataSourceKind::CephRbd,
        source_path: PathBuf::from("ceph-rbd://cluster/image"),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = DataSourceStorage::source_db(
        &source.id.0,
        Some(domain::DataSourcePlatform::Linux.as_storage_str()),
        Some("vm_disk".to_string()),
    );
    storage.import_state = "ready".to_string();
    DataSourceRepo::new(connection)
        .insert_with_storage(&case_id, &source, &storage)
        .expect("insert derived source");
    source.id
}

fn finish_ready(
    connection: &rusqlite::Connection,
    source_id: &DataSourceId,
    phase: ProcessingPhase,
) {
    let repository = DataSourceProcessingPhaseRepo::new(connection);
    let claim = repository
        .claim(source_id, phase, 1, &"a".repeat(64), "test-owner")
        .expect("claim phase");
    let ProcessingPhaseClaim::Acquired(record) = claim else {
        panic!("phase should be acquired");
    };
    repository
        .finish(
            source_id,
            phase,
            ProcessingPhaseCompletion::new(
                1,
                &"a".repeat(64),
                record.owner_id.as_deref().expect("owner"),
                record.attempt_id.as_deref().expect("attempt"),
                ProcessingPhaseTransition::ready(r#"{"rows":1}"#),
            ),
        )
        .expect("finish phase");
}

fn finish_failed(
    connection: &rusqlite::Connection,
    source_id: &DataSourceId,
    phase: ProcessingPhase,
    fingerprint: &str,
    error: &str,
) {
    let repository = DataSourceProcessingPhaseRepo::new(connection);
    let claim = repository
        .claim(source_id, phase, 1, fingerprint, "test-owner")
        .expect("claim phase");
    let ProcessingPhaseClaim::Acquired(record) = claim else {
        panic!("phase should be acquired");
    };
    repository
        .finish(
            source_id,
            phase,
            ProcessingPhaseCompletion::new(
                1,
                fingerprint,
                record.owner_id.as_deref().expect("owner"),
                record.attempt_id.as_deref().expect("attempt"),
                ProcessingPhaseTransition::failed("{}", error),
            ),
        )
        .expect("fail phase");
}

#[test]
fn summary_is_absent_when_no_processing_ledger_exists() {
    let connection = persistence_sqlite::open_in_memory().expect("open database");
    let source_id = insert_derived_source(&connection);

    let summary =
        get_data_source_processing_summary(&connection, &source_id).expect("query summary");

    assert!(summary.is_none());
}

#[test]
fn summary_aggregates_backend_phase_state_without_frontend_inference() {
    let connection = persistence_sqlite::open_in_memory().expect("open database");
    let source_id = insert_derived_source(&connection);
    finish_ready(&connection, &source_id, ProcessingPhase::Catalog);
    DataSourceProcessingPhaseRepo::new(&connection)
        .upsert(&source_id, ProcessingPhase::Graph, 1, &"b".repeat(64))
        .expect("insert pending phase");

    let summary = get_data_source_processing_summary(&connection, &source_id)
        .expect("query summary")
        .expect("processing summary");

    assert_eq!(summary.state, "pending");
    assert_eq!(summary.total_count, 2);
    assert_eq!(summary.ready_count, 1);
    assert_eq!(summary.pending_count, 1);
    assert_eq!(summary.phases[0].phase, "catalog");
    assert_eq!(summary.phases[0].state, "ready");
    assert_eq!(summary.phases[1].phase, "graph");
    assert_eq!(summary.phases[1].state, "pending");
}

#[test]
fn summary_tracks_observed_phase_states_without_fixed_completion() {
    let connection = persistence_sqlite::open_in_memory().expect("open database");
    let source_id = insert_derived_source(&connection);
    finish_ready(&connection, &source_id, ProcessingPhase::Catalog);
    DataSourceProcessingPhaseRepo::new(&connection)
        .upsert(&source_id, ProcessingPhase::Graph, 1, &"b".repeat(64))
        .expect("insert pending graph phase");

    let pending = get_data_source_processing_summary(&connection, &source_id)
        .unwrap()
        .unwrap();
    assert_eq!(pending.state, "pending");
    assert_eq!(pending.total_count, 2);
    assert_eq!(pending.ready_count, 1);
    assert_eq!(pending.pending_count, 1);

    finish_ready(&connection, &source_id, ProcessingPhase::Graph);
    let ready = get_data_source_processing_summary(&connection, &source_id)
        .unwrap()
        .unwrap();
    assert_eq!(ready.state, "ready");
    assert_eq!(ready.total_count, 2);
    assert_eq!(ready.ready_count, 2);
    assert_eq!(ready.pending_count, 0);
}

#[test]
fn catalog_without_post_catalog_rows_reports_only_its_actual_completion() {
    let connection = persistence_sqlite::open_in_memory().expect("open database");
    let source_id = insert_derived_source(&connection);
    finish_ready(&connection, &source_id, ProcessingPhase::Catalog);
    let summary = get_data_source_processing_summary(&connection, &source_id)
        .unwrap()
        .unwrap();
    assert_eq!(summary.state, "ready");
    assert_eq!(summary.total_count, 1);
    assert_eq!(summary.ready_count, 1);
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.phases.len(), 1);
    assert_eq!(summary.phases[0].phase, "catalog");
}

#[test]
fn summary_reports_the_most_recent_phase_error_by_timestamp() {
    let connection = persistence_sqlite::open_in_memory().expect("open database");
    let source_id = insert_derived_source(&connection);
    finish_failed(
        &connection,
        &source_id,
        ProcessingPhase::Graph,
        &"a".repeat(64),
        "newer graph error",
    );
    finish_failed(
        &connection,
        &source_id,
        ProcessingPhase::Search,
        &"b".repeat(64),
        "older search error",
    );
    connection
        .execute(
            "UPDATE data_source_processing_phases
             SET updated_at = '2026-07-18 02:00:00'
             WHERE data_source_id = ?1 AND phase = 'graph'",
            [&source_id.0],
        )
        .expect("set graph failure");
    connection
        .execute(
            "UPDATE data_source_processing_phases
             SET updated_at = '2026-07-18 01:00:00'
             WHERE data_source_id = ?1 AND phase = 'search'",
            [&source_id.0],
        )
        .expect("set search failure");

    let summary = get_data_source_processing_summary(&connection, &source_id)
        .expect("query summary")
        .expect("processing summary");

    assert_eq!(summary.last_error.as_deref(), Some("newer graph error"));
}
