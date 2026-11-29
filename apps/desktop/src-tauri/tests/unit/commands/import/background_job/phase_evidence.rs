use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, processing_phase_repo::DataSourceProcessingPhaseRepo,
};

pub(super) fn emit(conn: &rusqlite::Connection, case: &domain::CaseId) {
    for source in DataSourceRepo::new(conn).find_by_case(case).unwrap() {
        for phase in DataSourceProcessingPhaseRepo::new(conn)
            .list_for_data_source(&source.id)
            .unwrap()
        {
            let duration = phase
                .started_at
                .as_ref()
                .zip(phase.completed_at.as_ref())
                .map(|(start, end)| {
                    let start = chrono::NaiveDateTime::parse_from_str(start, "%Y-%m-%d %H:%M:%S")
                        .expect("phase start timestamp");
                    let end = chrono::NaiveDateTime::parse_from_str(end, "%Y-%m-%d %H:%M:%S")
                        .expect("phase completion timestamp");
                    (end - start).num_seconds()
                });
            let stats: serde_json::Value =
                serde_json::from_str(&phase.stats_json).expect("phase statistics");
            eprintln!(
                "[storage-import][phase] {}",
                serde_json::json!({
                    "sourceId": source.id.0,
                    "sourceName": source.name,
                    "phase": phase.phase.as_str(),
                    "state": phase.state.as_str(),
                    "startedUtc": phase.started_at,
                    "completedUtc": phase.completed_at,
                    "durationSeconds": duration,
                    "timestampResolutionSeconds": 1,
                    "stats": stats,
                    "error": phase.last_error,
                })
            );
        }
    }
}
