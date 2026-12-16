use std::collections::BTreeSet;

use domain::{
    structure::{
        AcquisitionId, ReadPriority, StructureGoal, StructureImportAnalysisMode,
        StructureImportOptions, StructureImportSetMember, StructureInputRef, StructureIntakeRef,
        StructureResourcePolicy, StructureSourceImportOptions, StructureSubmission,
        VersionSelection,
    },
    DataSourceKind,
};
use import_core::{import_analysis::ImportAnalysisMode, import_precheck::ImportSourceConfig};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::{StructureImportError, StructureImportRequest};

pub(super) fn prepare(
    request: &StructureImportRequest<'_, impl persistence_sqlite::CaseReadAccess + ?Sized>,
) -> Result<StructureSubmission, StructureImportError> {
    if request.sources.is_empty() {
        return Err(StructureImportError::EmptySources);
    }
    let mut inputs = Vec::with_capacity(request.sources.len());
    let mut sources = Vec::with_capacity(request.sources.len());
    for (index, config) in request.sources.iter().enumerate() {
        let authorization = domain::structure::canonical_identity_digest(
            "structure-import-authorization-v1",
            &(
                &request.case_id.0,
                request.client_request_key,
                index,
                &config.source_path,
                config.kind.to_string(),
                config.platform.as_storage_str(),
                &config.profile,
            ),
        )?;
        let source_id = config
            .existing_data_source_id
            .as_ref()
            .map(|id| id.0.clone())
            .unwrap_or_else(|| format!("structure-source-{authorization}"));
        let input = input(request, config, &source_id, &authorization)?;
        inputs.push(input);
        sources.push(source_options(request, config, source_id)?);
    }
    let submission = StructureSubmission {
        case_id: request.case_id.0.clone(),
        inputs,
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory, StructureGoal::Analyze]),
        analysis_profiles: BTreeSet::from(["native-import".into()]),
        resource_policy: resource_policy(),
        adapter_hints: BTreeSet::new(),
        import_options: Some(StructureImportOptions {
            sources,
            analysis_mode: match request.analysis_mode {
                ImportAnalysisMode::MetadataOnly => StructureImportAnalysisMode::MetadataOnly,
                ImportAnalysisMode::BudgetedContent => StructureImportAnalysisMode::BudgetedContent,
                ImportAnalysisMode::FullContent => StructureImportAnalysisMode::FullContent,
            },
            max_import_workers: worker_limit(request.max_import_workers)?,
            max_analysis_workers: worker_limit(request.max_analysis_workers)?,
        }),
    };
    submission.validate()?;
    Ok(submission)
}

fn input(
    request: &StructureImportRequest<'_, impl persistence_sqlite::CaseReadAccess + ?Sized>,
    config: &ImportSourceConfig,
    source_id: &str,
    authorization: &str,
) -> Result<StructureInputRef, StructureImportError> {
    let intake = StructureIntakeRef {
        case_id: request.case_id.0.clone(),
        ticket_id: format!("structure-intake-{authorization}"),
        source_id: source_id.into(),
        acquisition_id: AcquisitionId(format!("structure-acquisition-{authorization}")),
    };
    if config.existing_data_source_id.is_some() {
        let id = domain::DataSourceId(source_id.into());
        let sources = DataSourceRepo::new(request.connection);
        if sources.case_id(&id)? != *request.case_id
            || sources.source_kind(&id)? != config.kind
            || std::path::Path::new(&sources.source_path(&id)?) != config.source_path
        {
            return Err(StructureImportError::InputSettings);
        }
        if config.kind == DataSourceKind::NestedRange {
            let stored =
                persistence_sqlite::repositories::structure_intake_repo::StructureIntakeRepo::new(
                    request.connection,
                )
                .find(&request.case_id.0, &intake.ticket_id)
                .map_err(crate::structure_intake_service::StructureIntakeServiceError::from)?;
            if let Some(stored) = stored {
                if stored.input != intake {
                    return Err(StructureImportError::InputSettings);
                }
                return Ok(StructureInputRef::Intake { intake });
            }
        }
        match SourceRevisionRepo::new(request.connection).current(&request.case_id.0, source_id) {
            Ok((reference, content)) => {
                return Ok(StructureInputRef::Registered {
                    capture: domain::structure::SourceCaptureRef::new(
                        reference,
                        content.acquisition_id,
                    )
                    .map_err(|_| StructureImportError::InputSettings)?,
                });
            }
            Err(error) if error.is_not_found() && config.kind == DataSourceKind::NestedRange => {}
            Err(error) => return Err(error.into()),
        }
    } else if config.kind == DataSourceKind::NestedRange {
        return Err(StructureImportError::InputSettings);
    }
    Ok(StructureInputRef::Intake { intake })
}

fn source_options(
    request: &StructureImportRequest<'_, impl persistence_sqlite::CaseReadAccess + ?Sized>,
    config: &ImportSourceConfig,
    source_id: String,
) -> Result<StructureSourceImportOptions, StructureImportError> {
    let mut profile = config.profile.clone();
    let mut platform = config.platform;
    if config.kind == DataSourceKind::NestedRange {
        let storage = DataSourceRepo::new(request.connection)
            .find_storage(&domain::DataSourceId(source_id.clone()))?
            .ok_or(StructureImportError::InputSettings)?;
        platform = domain::DataSourcePlatform::parse_explicit(&storage.platform)
            .map_err(|_| StructureImportError::InputSettings)?;
        if platform != config.platform
            || config
                .profile
                .as_ref()
                .is_some_and(|value| Some(value) != storage.profile.as_ref())
        {
            return Err(StructureImportError::InputSettings);
        }
        profile = storage.profile;
    }
    Ok(StructureSourceImportOptions {
        source_id,
        source_kind: config.kind.clone(),
        platform,
        profile,
        import_set: config
            .import_set
            .as_ref()
            .map(|member| StructureImportSetMember {
                id: member.import_set_id.clone(),
                index: member.member_index,
                count: member.member_count,
            }),
    })
}

fn resource_policy() -> StructureResourcePolicy {
    StructureResourcePolicy {
        bytes: 1536 * source_kernel::resource_budget::MIB,
        readers: u32::MAX,
        handles: u32::MAX,
        cpu: source_kernel::resource_budget::default_cpu_budget() as u32,
        io_domains: u32::MAX,
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 128,
        page_rows: 512,
        page_bytes: 4 * 1024 * 1024,
    }
}

fn worker_limit(workers: Option<usize>) -> Result<Option<u32>, StructureImportError> {
    workers
        .map(|workers| u32::try_from(workers).map_err(|_| StructureImportError::InputSettings))
        .transpose()
}

pub(super) fn bootstrap_kind(
    kind: &DataSourceKind,
) -> Result<domain::structure::StructureBootstrapSourceKind, StructureImportError> {
    use domain::structure::StructureBootstrapSourceKind as Kind;
    match kind {
        DataSourceKind::Raw => Ok(Kind::RawFile),
        DataSourceKind::E01 => Ok(Kind::E01File),
        DataSourceKind::LocalDisk => Ok(Kind::LocalDisk),
        DataSourceKind::LogicalDirectory => Ok(Kind::LogicalDirectory),
        DataSourceKind::LogicalArchive => Ok(Kind::LogicalArchive),
        DataSourceKind::AndroidSparse => Ok(Kind::AndroidSparse),
        DataSourceKind::NestedRange => Ok(Kind::NestedRange),
        _ => Err(StructureImportError::SourceKind),
    }
}
