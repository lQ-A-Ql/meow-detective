use domain::DataSourcePlatform;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;

use super::fixture::Fixture;

impl Fixture {
    pub fn set_platform(&self, platform: DataSourcePlatform) {
        persistence_sqlite::test_fixtures::set_source_platform(
            &self.conn,
            &self.source().id,
            platform.as_storage_str(),
        )
        .unwrap();
    }

    pub fn assert_no_phase_records(&self) {
        let phase = DataSourceProcessingPhaseRepo::new(&self.conn);
        assert!(phase
            .list_for_data_source(&self.source().id)
            .unwrap()
            .is_empty());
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
