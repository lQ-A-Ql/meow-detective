use super::native_output;
use super::state::ExtractionState;
use crate::analysis_service::candidates::LINUX_CATALOG_METADATA_KEY;
use crate::analysis_service::error::AnalysisServiceError;
use persistence_source::repositories::AnalysisScanRepo;
use persistence_source::repositories::DataSourceRepo;
use persistence_source::repositories::SourceMetaRepo;
use persistence_source::repositories::ANALYSIS_SCAN_REVISION_KEY;
use persistence_source::SourceReadAccess;
use persistence_source::SourceWriteSession;

pub(super) fn commit_analysis_control(
    conn: &mut SourceWriteSession,
    state: &mut ExtractionState,
    mut native_generation: native_output::StagedGeneration,
) -> Result<persistence_source::store::SourceStore, AnalysisServiceError> {
    let clean_scans = std::mem::take(&mut state.clean_scans);
    let diagnostic_scans = std::mem::take(&mut state.diagnostic_scans);
    let complete_scans = std::mem::take(&mut state.complete_scans);
    let linux_catalog = state.linux_catalog.take();
    let publication = conn.with_immediate_tx(|transaction| {
        let publication = native_generation.bind(transaction)?;
        let checkpoints_written = AnalysisScanRepo::new(transaction)
            .insert_all_checkpoint_batch_in_transaction(
                &clean_scans,
                &diagnostic_scans,
                &complete_scans,
            )?;
        if let Some(catalog) = linux_catalog {
            let value = serde_json::to_string(&catalog).map_err(|error| {
                AnalysisServiceError::Other(format!("encode Linux analysis catalog: {error}"))
            })?;
            let metadata = SourceMetaRepo::new(transaction);
            metadata.write(LINUX_CATALOG_METADATA_KEY, &value)?;
            if !checkpoints_written {
                metadata.bump_revision(ANALYSIS_SCAN_REVISION_KEY)?;
            }
        }
        Ok::<_, AnalysisServiceError>(publication)
    })?;
    drop(publication);
    native_generation.commit();
    Ok(native_generation.source_store().clone())
}

pub(super) fn output_artifact_count(
    _connection: &(impl SourceReadAccess + ?Sized),
    store: &persistence_source::store::SourceReadHandle,
) -> Result<u64, AnalysisServiceError> {
    let snapshot = store.read_snapshot();
    Ok(persistence_source::repositories::ArtifactRepo::count_store_snapshot(store, &snapshot)?)
}

pub(super) fn resolve_output_data_source_id(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<String, AnalysisServiceError> {
    let source_ids = DataSourceRepo::new(conn).list_source_ids()?;
    match source_ids.as_slice() {
        [data_source_id] => Ok(data_source_id.0.clone()),
        [] => Err(AnalysisServiceError::InvalidInput(
            "analysis output source database has no registered data source".to_string(),
        )),
        _ => Err(AnalysisServiceError::InvalidInput(
            "analysis output source database contains multiple data sources".to_string(),
        )),
    }
}

pub(super) fn validate_artifact_source_attribution(
    artifacts: &[domain::Artifact],
    data_source_id: &str,
) -> Result<(), AnalysisServiceError> {
    for artifact in artifacts {
        let Some(attributed_source) = artifact
            .attrs
            .get("dataSourceId")
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        if attributed_source != data_source_id {
            return Err(AnalysisServiceError::InvalidInput(format!(
                "artifact '{}' attributes data source '{}', but the source database owns '{}'",
                artifact.id.0, attributed_source, data_source_id
            )));
        }
    }
    Ok(())
}
