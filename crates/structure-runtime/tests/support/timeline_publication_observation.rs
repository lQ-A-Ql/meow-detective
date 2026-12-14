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
            let connection = persistence_sqlite::open_existing_case_read_only(&self.database)
                .expect("timeline observation database");
            let transaction = connection.unchecked_transaction().unwrap();
            let mut statement = transaction
                .prepare(
                    "SELECT canonical.state,investigation.state,
                        json_extract(version.version_json,'$.definition.payload.manifest.binding.receipt.id')
                     FROM lineage_projection_intents canonical
                     JOIN lineage_projection_intents investigation
                        USING(case_id,assertion_version_id,manifest_sha256)
                     JOIN provenance_assertion_versions version
                        ON version.case_id=canonical.case_id
                        AND version.version_id=canonical.assertion_version_id
                     WHERE canonical.case_id=?1
                        AND canonical.projection='native-execution-facts-v1'
                        AND investigation.projection='native-investigation-v1'
                        AND json_extract(version.version_json,
                            '$.definition.payload.manifest.binding.receipt.generation.sourceRevision.sourceId')=?2
                        AND EXISTS(
                            SELECT 1 FROM structure_run_activity_definitions activity
                            WHERE activity.case_id=canonical.case_id
                                AND activity.run_id=?3
                                AND activity.work_key=json_extract(version.version_json,
                                    '$.definition.payload.manifest.binding.workKey')
                                AND json_extract(activity.definition_json,'$.work.operationId')='process-artifacts'
                        )
                        AND json_extract(version.version_json,
                            '$.definition.payload.manifest.binding.owner.key.runId')=?3
                        AND json_extract(version.version_json,
                            '$.definition.payload.manifest.binding.owner.attemptId')=?4",
                )
                .unwrap();
            statement
                .query_map(
                    [case_id, source_id, &self.owner.key.run_id, &self.owner.attempt_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
        });
    }
}
