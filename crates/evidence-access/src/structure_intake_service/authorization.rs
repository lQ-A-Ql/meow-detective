use domain::{
    structure::{StructureBootstrapDefinition, StructureInputRef, STRUCTURE_BOOTSTRAP_SCHEMA},
    DataSourceId,
};
use persistence_sqlite::repositories::{
    case_repo::CaseRepo,
    datasource_repo::DataSourceRepo,
    structure_intake_repo::{StructureIntakeRecord, StructureIntakeRepo},
};

use super::{
    locator::{source_kind, IntakeLocator},
    PrepareStructureIntake, StructureIntakeServiceError,
};

pub fn prepare_structure_intake(
    request: PrepareStructureIntake<'_>,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
    if !request.connection.is_autocommit() {
        return Err(StructureIntakeServiceError::ActiveTransaction);
    }
    let submission = request.submission;
    let request_sha256 = submission
        .fingerprint()
        .map_err(|_| StructureIntakeServiceError::InvalidAuthorization)?;
    if request.active_case_id.0 != submission.case_id || request.input.case_id != submission.case_id
    {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    if !submission.inputs.contains(&StructureInputRef::Intake {
        intake: request.input.clone(),
    }) || !valid_storage_id(&request.input.source_id)
    {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    let definition = StructureBootstrapDefinition {
        schema_version: STRUCTURE_BOOTSTRAP_SCHEMA,
        input: request.input.clone(),
        request_sha256,
        source_kind: request.source_kind,
    };
    let kind = source_kind(request.source_kind)?;
    let path = request
        .source_path
        .canonicalize()
        .map_err(super::capture::input_io)?;
    if !path.is_file() {
        return Err(StructureIntakeServiceError::UnsupportedSource {
            kind: request.source_kind,
        });
    }
    if CaseRepo::new(request.connection)
        .find_by_id(request.active_case_id)?
        .is_none()
    {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    let repo = StructureIntakeRepo::new(request.connection);
    if let Some(stored) = repo.find(&request.input.case_id, &request.input.ticket_id)? {
        let locator = IntakeLocator::from_record(&stored)?;
        if locator.definition != definition || locator.source_path != path {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        return Ok(definition);
    }
    if DataSourceRepo::new(request.connection)
        .find_storage(&DataSourceId(request.input.source_id.clone()))?
        .is_some()
    {
        return Err(StructureIntakeServiceError::SourceCollision);
    }
    let source = crate::datasource_service::LvmDiscoverySource::new(
        path.to_str()
            .ok_or(StructureIntakeServiceError::InvalidLocator)?,
        kind,
    );
    let snapshot = crate::source_runtime::snapshot::SourceSnapshot::capture_images(&[source])
        .map_err(super::capture::input_io)?;
    let locator = IntakeLocator {
        definition: definition.clone(),
        source_path: path,
        snapshot,
    };
    repo.insert_pending(&StructureIntakeRecord::pending(
        request.input.clone(),
        definition.request_sha256.clone(),
        serde_json::to_string(&locator)?,
    )?)?;
    Ok(definition)
}

pub fn load_structure_intake_definition(
    connection: &rusqlite::Connection,
    active_case_id: &domain::CaseId,
    ticket_id: &str,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
    let record = StructureIntakeRepo::new(connection)
        .find(&active_case_id.0, ticket_id)?
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    Ok(IntakeLocator::from_record(&record)?.definition)
}

pub(super) fn valid_storage_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
