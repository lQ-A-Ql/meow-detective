use std::{path::PathBuf, sync::OnceLock};

use domain::{
    analysis_query::AnalysisExtractionProgressDto, import::TimelineWork, structure::RunOwner,
    structure_query::RunSignal,
};
use import_core::native_processing_service::NativeProcessingProgress;

pub struct TimelinePublicationObservation {
    database: PathBuf,
    owner: RunOwner,
    states: OnceLock<Vec<(String, String, String)>>,
}

impl TimelinePublicationObservation {
    pub fn new(database: PathBuf, owner: RunOwner) -> Self {
        Self {
            database,
            owner,
            states: OnceLock::new(),
        }
    }

    pub fn states(&self) -> &[(String, String, String)] {
        self.states.get().expect("actual timeline execution")
    }
}

impl NativeProcessingProgress for TimelinePublicationObservation {
    fn run_changed(&self, _signal: &RunSignal) {}

    fn analysis(&self, _progress: AnalysisExtractionProgressDto) {}

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        _work: TimelineWork,
        _done: u64,
        _total: Option<u64>,
    ) {
        self.states.get_or_init(|| {
            let mut connection = persistence_sqlite::CaseReadSession::open(&self.database)
                .expect("timeline observation database");
            connection
                .with_read_snapshot(|snapshot| {
                    persistence_sqlite::test_fixtures::runtime::timeline_projection_states(
                        snapshot,
                        case_id,
                        source_id,
                        &self.owner,
                    )
                })
                .unwrap()
        });
    }
}
