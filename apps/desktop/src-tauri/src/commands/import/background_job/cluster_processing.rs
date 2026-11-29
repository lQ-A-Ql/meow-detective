use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use transport::CommandError;

use super::types::BackgroundDerivedSourceProcessingJob;

pub(crate) fn continue_derived_source_processing(
    job: &BackgroundDerivedSourceProcessingJob,
    cancel_token: &Arc<AtomicBool>,
) -> Result<(), CommandError> {
    let connection = app_services::connection::open_existing_case_db(&job.db_path)
        .map_err(app_services::connection::command_error_from_db)?;
    let mut failures = Vec::new();
    for data_source_id in &job.source_ids {
        if cancel_token.load(Ordering::Relaxed) {
            tracing::info!(
                import_set_id = %job.import_set_id,
                data_source_id = %data_source_id.0,
                "Stopped derived-source post-Catalog processing after cancellation"
            );
            return Ok(());
        }
        match app_services::source_processing::finalize_source_processing_with_cancel(
            &connection,
            &job.case_root,
            &job.case_id,
            data_source_id,
            cancel_token.clone(),
        ) {
            Ok(report) => tracing::info!(
                import_set_id = %job.import_set_id,
                data_source_id = %data_source_id.0,
                failed_phases = report.failed_count(),
                deferred_phases = report.deferred_count(),
                unfinished_phases = report.unfinished_count(),
                "Derived-source layered processing completed"
            ),
            Err(error) => {
                tracing::warn!(
                    import_set_id = %job.import_set_id,
                    data_source_id = %data_source_id.0,
                    error = %error,
                    "Derived-source layered processing failed before phase reporting"
                );
                failures.push(format!("{}: {error}", data_source_id.0));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(CommandError::internal(format!(
            "{} derived source(s) failed before layered phase reporting: {}",
            failures.len(),
            failures.join("; ")
        )))
    }
}
