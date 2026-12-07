use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use import_core::import_pipeline::ImportEventSink;
use persistence_sqlite::repositories::case_repo::CaseRepo;

pub struct CatalogWriter {
    pub database: PathBuf,
    pub case_id: domain::CaseId,
    pub commits: AtomicUsize,
}

impl ImportEventSink for CatalogWriter {
    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, percent: u32) {
        if percent == 0 || percent == 100 {
            return;
        }
        let connection = persistence_sqlite::open_existing(&self.database).unwrap();
        connection.busy_timeout(std::time::Duration::ZERO).unwrap();
        let transaction = rusqlite::Transaction::new_unchecked(
            &connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .unwrap();
        let repository = CaseRepo::new(&transaction);
        let mut case = repository.find_by_id(&self.case_id).unwrap().unwrap();
        case.name = "Updated during native filesystem enumeration".into();
        repository.update(&case).unwrap();
        transaction.commit().unwrap();
        self.commits.fetch_add(1, Ordering::AcqRel);
    }

    fn job_progress(&self, _: &str, _: u32, _: &str) {}
    fn data_source_imported(&self, _: &str, _: &domain::source_query::DataSourceSummary, _: &str) {}
    fn import_phase_progress(&self, _: &transport::dto::ImportPhaseProgressDto) {}
    fn import_partial_result(&self, _: &transport::dto::PartialResultDto) {}
    fn cache_index_status(&self, _: &transport::dto::IndexCacheStatusDto) {}
    fn job_cancellation(&self, _: &transport::dto::JobCancellationDto) {}
}
