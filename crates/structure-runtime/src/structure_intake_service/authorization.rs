use std::path::{Path, PathBuf};

use domain::{
    structure::{
        StructureBootstrapDefinition, StructureBootstrapSourceKind, StructureInputRef,
        StructureIntakeRef, StructureSourceImportOptions, StructureSubmission,
        STRUCTURE_BOOTSTRAP_SCHEMA,
    },
    CaseId, DataSourceId,
};
use evidence_access::source_runtime::SourceSnapshot;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StructureIntakeRecord;
use persistence_sqlite::repositories::StructureIntakeRepo;

use super::{
    admission, locator::IntakeLocator, nested::NestedAuthorization, PrepareStructureIntake,
    StructureIntakeServiceError,
};

pub(crate) struct InspectedInput {
    path: PathBuf,
    kind: StructureBootstrapSourceKind,
    snapshot: SourceSnapshot,
}

impl InspectedInput {
    pub(crate) fn inspect(
        requested: StructureBootstrapSourceKind,
        path: &Path,
    ) -> Result<Self, StructureIntakeServiceError> {
        let path = admission::source_path(requested, path)?;
        let (kind, snapshot) = admission::inspect(requested, &path)?;
        Ok(Self {
            path,
            kind,
            snapshot,
        })
    }
}

pub fn prepare_structure_intake(
    request: PrepareStructureIntake<'_>,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
    if request.connection.in_transaction() {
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
    let inspected = InspectedInput::inspect(request.source_kind, request.source_path)?;
    let source_options = match &submission.import_options {
        Some(options) => Some(
            options
                .sources
                .iter()
                .find(|options| options.source_id == request.input.source_id)
                .ok_or(StructureIntakeServiceError::InvalidAuthorization)?,
        ),
        None => None,
    };
    require_case(request.connection, request.active_case_id)?;
    authorize(
        request.connection,
        request.active_case_id,
        request.input,
        inspected,
        &request_sha256,
        source_options,
    )
}

pub(crate) fn authorize_import(
    connection: &persistence_sqlite::CaseWriteTx<'_>,
    case_id: &CaseId,
    submission: &StructureSubmission,
    inspections: Vec<Option<InspectedInput>>,
) -> Result<(), StructureIntakeServiceError> {
    let options = submission
        .import_options
        .as_ref()
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    if case_id.0 != submission.case_id {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    if submission.inputs.len() != inspections.len() || options.sources.len() != inspections.len() {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    require_case(connection, case_id)?;
    let fingerprint = submission
        .fingerprint()
        .map_err(|_| StructureIntakeServiceError::InvalidAuthorization)?;
    // Preparation emits inputs and options in request order, before canonical sorting.
    for ((input, options), inspected) in submission
        .inputs
        .iter()
        .zip(&options.sources)
        .zip(inspections)
    {
        match (input, inspected) {
            (StructureInputRef::Registered { .. }, _) => continue,
            (StructureInputRef::Intake { intake }, Some(inspected)) => {
                authorize(
                    connection,
                    case_id,
                    intake,
                    inspected,
                    &fingerprint,
                    Some(options),
                )?;
            }
            _ => return Err(StructureIntakeServiceError::InvalidAuthorization),
        }
    }
    Ok(())
}

fn require_case(
    connection: &impl persistence_sqlite::CaseReadAccess,
    case_id: &CaseId,
) -> Result<(), StructureIntakeServiceError> {
    if CaseRepo::new(connection).find_by_id(case_id)?.is_none() {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    Ok(())
}

fn authorize(
    connection: &impl persistence_sqlite::CaseWriteAccess,
    case_id: &CaseId,
    input: &StructureIntakeRef,
    inspected: InspectedInput,
    fingerprint: &str,
    options: Option<&StructureSourceImportOptions>,
) -> Result<StructureBootstrapDefinition, StructureIntakeServiceError> {
    let InspectedInput {
        path,
        kind,
        snapshot,
    } = inspected;
    if input.case_id != case_id.0 {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    if !valid_storage_id(&input.source_id)
        || options.is_some_and(|o| {
            o.source_id != input.source_id || o.source_kind != kind.data_source_kind()
        })
    {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    let definition = StructureBootstrapDefinition {
        schema_version: STRUCTURE_BOOTSTRAP_SCHEMA,
        input: input.clone(),
        request_sha256: fingerprint.to_owned(),
        source_kind: kind,
    };
    if existing_authorization(connection, &path, &definition, options)? {
        return Ok(definition);
    }
    let nested = if kind == StructureBootstrapSourceKind::NestedRange {
        Some(NestedAuthorization::prepare(
            connection,
            case_id,
            &DataSourceId(input.source_id.clone()),
            &path,
        )?)
    } else {
        None
    };
    let repo = StructureIntakeRepo::new(connection);
    let locator = IntakeLocator {
        definition: definition.clone(),
        source_path: path,
        snapshot,
        source_options: options.cloned(),
        nested,
    };
    repo.insert_pending(&StructureIntakeRecord::pending(
        input.clone(),
        definition.request_sha256.clone(),
        serde_json::to_string(&locator)?,
    )?)?;
    Ok(definition)
}

fn existing_authorization(
    connection: &impl persistence_sqlite::CaseReadAccess,
    path: &Path,
    definition: &StructureBootstrapDefinition,
    source_options: Option<&StructureSourceImportOptions>,
) -> Result<bool, StructureIntakeServiceError> {
    let input = &definition.input;
    let repo = StructureIntakeRepo::new(connection);
    if let Some(stored) = repo.find(&input.case_id, &input.ticket_id)? {
        let locator = IntakeLocator::from_record(&stored)?;
        if locator.definition != *definition
            || locator.source_path != path
            || locator.source_options.as_ref() != source_options
        {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        return Ok(true);
    }
    if definition.source_kind != domain::structure::StructureBootstrapSourceKind::NestedRange
        && DataSourceRepo::new(connection)
            .find_storage(&DataSourceId(input.source_id.clone()))?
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
