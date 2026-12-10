use domain::DataSourcePlatform;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    processing_phase_repo::{DataSourceProcessingPhaseRepo, ProcessingPhase},
};

use super::fixture::Fixture;

impl Fixture {
    pub fn set_platform(&self, platform: DataSourcePlatform) {
        self.conn
            .execute(
                "UPDATE data_sources SET platform=?2 WHERE id=?1",
                rusqlite::params![self.source().id.0, platform.as_storage_str()],
            )
            .unwrap();
    }

    pub fn assert_no_phase_records(&self) {
        let phase = DataSourceProcessingPhaseRepo::new(&self.conn);
        for kind in [
            ProcessingPhase::Graph,
            ProcessingPhase::Platform,
            ProcessingPhase::Artifacts,
            ProcessingPhase::Search,
            ProcessingPhase::Timeline,
        ] {
            assert!(phase.find(&self.source().id, kind).unwrap().is_none());
        }
        assert_eq!(
            DataSourceRepo::new(&self.conn)
                .find_storage(&self.source().id)
                .unwrap()
                .unwrap()
                .import_state,
            "ready"
        );
    }
}
