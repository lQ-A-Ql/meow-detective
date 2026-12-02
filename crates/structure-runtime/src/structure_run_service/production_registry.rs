use crate::structure_runtime::{
    goal_requirements::{register_requested_analysis, validate_analysis_profiles},
    native_catalog::{register_native_catalog, register_published_catalog, NativeCatalogInput},
    native_ceph::register_native_ceph,
    native_discovery::register_native_discovery,
    native_processing::{NativeProcessingInput, NativeProcessingSettings},
    registered_registry, ExecutableRegistry,
};
use domain::{
    structure::{SourceCaptureRef, StructureSubmission},
    CaseId, JobId,
};
use import_core::import_precheck::{ImportSetMemberConfig, ImportSourceConfig};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, structure_run_repo::StructureRunRepo,
};

use super::{StructureRunExecution, StructureRunServiceError};

pub(super) fn build(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
    captures: &[SourceCaptureRef],
) -> Result<ExecutableRegistry, StructureRunServiceError> {
    let mut registry = registered_registry()?;
    let Some(options) = &submission.import_options else {
        register_published_catalog(&mut registry)?;
        register_analysis(&mut registry, execution, submission, captures)?;
        return Ok(registry);
    };
    let job = StructureRunRepo::new(execution.connection)
        .get(&execution.owner.key)?
        .and_then(|record| record.registration.job_id)
        .map(JobId)
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    let sources = DataSourceRepo::new(execution.connection)
        .find_by_case(&CaseId(submission.case_id.clone()))?;
    let selected =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            execution.connection,
        )
        .required_input_source_ids(execution.owner)
        .map_err(crate::structure_runtime::target_control::TargetControlError::from)
        .map_err(crate::structure_runtime::RuntimeError::from)?;
    let mut inputs = Vec::new();
    let mut processing_inputs = Vec::new();
    let analysis_mode = match options.analysis_mode {
        domain::structure::StructureImportAnalysisMode::MetadataOnly => {
            import_core::import_analysis::ImportAnalysisMode::MetadataOnly
        }
        domain::structure::StructureImportAnalysisMode::BudgetedContent => {
            import_core::import_analysis::ImportAnalysisMode::BudgetedContent
        }
        domain::structure::StructureImportAnalysisMode::FullContent => {
            import_core::import_analysis::ImportAnalysisMode::FullContent
        }
    };
    let max_workers = options.max_analysis_workers.map(|workers| workers as usize);
    for capture in captures {
        if !selected.contains(&capture.source.source_id) {
            continue;
        }
        let source = sources
            .iter()
            .find(|source| source.id.0 == capture.source.source_id)
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        let settings = options
            .sources
            .iter()
            .find(|settings| settings.source_id == source.id.0)
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        if source.kind != settings.source_kind {
            return Err(StructureRunServiceError::InvalidRequest);
        }
        let config = import_config(source, settings)?;
        inputs.push(NativeCatalogInput {
            capture: capture.clone(),
            import_config: config,
            job_id: job.clone(),
            max_import_workers: options.max_import_workers,
        });
        processing_inputs.push(NativeProcessingInput {
            capture: capture.clone(),
            platform: settings.platform,
            analysis_mode,
            max_workers,
        });
    }
    register_native_discovery(&mut registry)?;
    register_native_catalog(
        &mut registry,
        inputs,
        execution.capabilities.import_events(),
        execution.capabilities.import_profiler(),
    )?;
    register_native_ceph(&mut registry)?;
    register_requested_analysis(
        &mut registry,
        &submission.goals,
        &submission.analysis_profiles,
        processing_inputs,
        NativeProcessingSettings {
            analysis_mode,
            max_workers,
            projection_policy: execution.capabilities.timeline_policy(),
        },
        execution.capabilities.processing_progress(),
    )?;
    Ok(registry)
}

fn register_analysis(
    registry: &mut ExecutableRegistry,
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
    captures: &[SourceCaptureRef],
) -> Result<(), StructureRunServiceError> {
    let requirements = validate_analysis_profiles(&submission.goals, &submission.analysis_profiles)
        .map_err(crate::structure_runtime::RuntimeError::from)?;
    if requirements.native.is_none() {
        register_requested_analysis(
            registry,
            &submission.goals,
            &submission.analysis_profiles,
            vec![],
            NativeProcessingSettings {
                analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
                max_workers: Some(submission.resource_policy.cpu as usize),
                projection_policy: execution.capabilities.timeline_policy(),
            },
            execution.capabilities.processing_progress(),
        )?;
        return Ok(());
    }
    let sources = DataSourceRepo::new(execution.connection);
    let required =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            execution.connection,
        )
        .required_input_source_ids(execution.owner)
        .map_err(crate::structure_runtime::target_control::TargetControlError::from)
        .map_err(crate::structure_runtime::RuntimeError::from)?;
    let mut inputs = Vec::new();
    for capture in captures {
        if !required.contains(&capture.source.source_id) {
            continue;
        }
        let storage = sources
            .find_storage(&domain::DataSourceId(capture.source.source_id.clone()))?
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        let platform = domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
            .map_err(|_| StructureRunServiceError::InvalidRequest)?;
        inputs.push(NativeProcessingInput {
            capture: capture.clone(),
            platform,
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
            max_workers: Some(submission.resource_policy.cpu as usize),
        });
    }
    register_requested_analysis(
        registry,
        &submission.goals,
        &submission.analysis_profiles,
        inputs,
        NativeProcessingSettings {
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
            max_workers: Some(submission.resource_policy.cpu as usize),
            projection_policy: execution.capabilities.timeline_policy(),
        },
        execution.capabilities.processing_progress(),
    )?;
    Ok(())
}

fn import_config(
    source: &domain::DataSource,
    settings: &domain::structure::StructureSourceImportOptions,
) -> Result<ImportSourceConfig, StructureRunServiceError> {
    let mut config = if source.kind == domain::DataSourceKind::NestedRange {
        let mut config = ImportSourceConfig::for_nested_range(source, settings.platform);
        config.profile = settings.profile.clone();
        config
    } else {
        ImportSourceConfig::from_registered(source, settings.platform, settings.profile.clone())
            .map_err(|_| StructureRunServiceError::InvalidRequest)?
    };
    config.import_set = settings
        .import_set
        .as_ref()
        .map(|member| ImportSetMemberConfig {
            import_set_id: member.id.clone(),
            member_index: member.index,
            member_count: member.count,
        });
    Ok(config)
}
