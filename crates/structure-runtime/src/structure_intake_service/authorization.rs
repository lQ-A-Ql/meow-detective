use domain::{
    structure::{StructureBootstrapDefinition, StructureInputRef, STRUCTURE_BOOTSTRAP_SCHEMA},
    DataSourceId,
};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StructureIntakeRecord;
use persistence_sqlite::repositories::StructureIntakeRepo;

use super::{
    admission, locator::IntakeLocator, nested::NestedAuthorization, PrepareStructureIntake,
    StructureIntakeServiceError,
};

pub fn prepare_structure_intake(
    request: PrepareStructureIntake<'_>,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
    if request.connection.in_transaction() {
        return Err(StructureIntakeServiceError::ActiveTransaction);
    }
    authorize(request)
}

pub(crate) fn prepare_structure_intake_in_transaction(
    request: PrepareStructureIntake<'_, persistence_sqlite::CaseWriteTx<'_>>,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
    authorize(request)
}
fn authorize<S: persistence_sqlite::CaseWriteAccess + ?Sized>(
    request: PrepareStructureIntake<'_, S>,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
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
    let path = admission::source_path(request.source_kind, request.source_path)?;
    let (actual_kind, snapshot) = admission::inspect(request.source_kind, &path)?;
    let source_options = match &submission.import_options {
        Some(options) => Some(
            options
                .sources
                .iter()
                .find(|options| {
                    options.source_id == request.input.source_id
                        && options.source_kind == actual_kind.data_source_kind()
                })
                .ok_or(StructureIntakeServiceError::InvalidAuthorization)?
                .clone(),
        ),
        None => None,
    };
    let definition = StructureBootstrapDefinition {
        schema_version: STRUCTURE_BOOTSTRAP_SCHEMA,
        input: request.input.clone(),
        request_sha256,
        source_kind: actual_kind,
    };
    if existing_authorization(&request, &path, &definition, &source_options)? {
        return Ok(definition);
    }
    let nested = if actual_kind == domain::structure::StructureBootstrapSourceKind::NestedRange {
        Some(NestedAuthorization::prepare(
            &*request.connection,
            request.active_case_id,
            &DataSourceId(request.input.source_id.clone()),
            &path,
        )?)
    } else {
        None
    };
    let repo = StructureIntakeRepo::new(&*request.connection);
    let locator = IntakeLocator {
        definition: definition.clone(),
        source_path: path,
        snapshot,
        source_options,
        nested,
    };
    repo.insert_pending(&StructureIntakeRecord::pending(
        request.input.clone(),
        definition.request_sha256.clone(),
        serde_json::to_string(&locator)?,
    )?)?;
    Ok(definition)
}

fn existing_authorization<S: persistence_sqlite::CaseReadAccess + ?Sized>(
    request: &PrepareStructureIntake<'_, S>,
    path: &std::path::Path,
    definition: &StructureBootstrapDefinition,
    source_options: &Option<domain::structure::StructureSourceImportOptions>,
) -> Result<bool, StructureIntakeServiceError> {
    if CaseRepo::new(&*request.connection)
        .find_by_id(request.active_case_id)?
        .is_none()
    {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    let repo = StructureIntakeRepo::new(&*request.connection);
    if let Some(stored) = repo.find(&request.input.case_id, &request.input.ticket_id)? {
        let locator = IntakeLocator::from_record(&stored)?;
        if locator.definition != *definition
            || locator.source_path != path
            || locator.source_options != *source_options
        {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        return Ok(true);
    }
    if definition.source_kind != domain::structure::StructureBootstrapSourceKind::NestedRange
        && DataSourceRepo::new(&*request.connection)
            .find_storage(&DataSourceId(request.input.source_id.clone()))?
            .is_some()
    {
        return Err(StructureIntakeServiceError::SourceCollision);
    }
    Ok(false)
}

pub fn load_structure_intake_definition(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
