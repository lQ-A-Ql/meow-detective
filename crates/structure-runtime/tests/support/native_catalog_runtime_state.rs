use domain::{structure::SourceCaptureRef, DataSourceId};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

use super::catalog_fixture::Fixture;

impl Fixture {
    pub fn state(&self, capture: &SourceCaptureRef) -> String {
        DataSourceRepo::new(&self.connection)
            .find_storage(&DataSourceId(capture.source.source_id.clone()))
            .unwrap()
            .unwrap()
            .import_state
    }
}
