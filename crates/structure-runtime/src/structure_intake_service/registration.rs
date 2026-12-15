use chrono::Utc;
use domain::{
    structure::{SourceRevisionContent, SourceRevisionRef},
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
    DataSourceProvenanceStatus,
};
use persistence_source::control::{open_source_db, safe_case_managed_destination, source_db_path};
use persistence_sqlite::repositories::{
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    source_revision_repo::SourceRevisionRepo,
};

use super::{
    locator::IntakeLocator, persistence, StructureIntakeExecution, StructureIntakeServiceError,
};

pub(super) fn validate_case_directory(
    execution: &StructureIntakeExecution<'_>,
) -> Result<(), StructureIntakeServiceError> {
    let expected = persistence_sqlite::case_root_from_connection(execution.connection)?
        .ok_or(StructureIntakeServiceError::CaseDirectoryMismatch)?;
    let root = execution
        .case_root
        .canonicalize()
        .map_err(super::capture::input_io)?;
    let expected = expected.canonicalize().map_err(super::capture::input_io)?;
    if root != expected {
        return Err(StructureIntakeServiceError::CaseDirectoryMismatch);
    }
    Ok(())
}

pub(super) fn open(
    execution: &StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
) -> Result<rusqlite::Connection, StructureIntakeServiceError> {
    let id = DataSourceId(locator.definition.input.source_id.clone());
    if !super::authorization::valid_storage_id(&id.0) {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    let destination = source_db_path(execution.case_root, &id);
    safe_case_managed_destination(execution.case_root, &destination)?;
    let existed = destination.exists();
    let source = if locator.nested.is_some() {
        DataSourceRepo::new(execution.connection)
            .find_by_case(execution.active_case_id)?
            .into_iter()
            .find(|source| source.id == id)
            .ok_or(StructureIntakeServiceError::InvalidAuthorization)?
    } else {
        data_source(locator)?
    };
    let transaction = rusqlite::Transaction::new_unchecked(
        execution.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    super::execution::require_owner(execution)?;
    let repository = DataSourceRepo::new(execution.connection);
    if repository.find_storage(&id)?.is_some() {
        validate_source(execution.connection, locator)?;
    } else {
        if existed {
            return Err(StructureIntakeServiceError::SourceCollision);
        }
        let mut storage = source_storage(locator, &id);
        storage.import_state = if locator.definition.source_kind.requires_observation() {
            "pending"
        } else {
            "freezing"
        }
        .into();
        repository.insert_with_storage(
            &CaseId(locator.definition.input.case_id.clone()),
            &source,
            &storage,
        )?;
    }
    if let Some(member) = locator
        .source_options
        .as_ref()
        .and_then(|options| options.import_set.as_ref())
    {
        persistence_sqlite::repositories::linux_import_set_repo::LinuxImportSetRepo::new(
            &transaction,
        )
        .bind_member_source(&locator.definition.input.case_id, member, &id.0)?;
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    let control = open_source_db(execution.case_root, &id)?;
    persistence::save_definition(&control, locator)?;
    DataSourceRepo::new(&control)
        .upsert_source_local_metadata(&CaseId(locator.definition.input.case_id.clone()), &source)?;
    Ok(control)
}

pub(super) fn validate_source(
    connection: &rusqlite::Connection,
    locator: &IntakeLocator,
) -> Result<(), StructureIntakeServiceError> {
    let repository = DataSourceRepo::new(connection);
    let id = DataSourceId(locator.definition.input.source_id.clone());
    if repository.case_id(&id)?.0 != locator.definition.input.case_id
        || repository.source_kind(&id)? != locator.kind()
        || std::path::Path::new(&repository.source_path(&id)?) != locator.source_path
    {
        return Err(StructureIntakeServiceError::SourceCollision);
    }
    let storage = repository
        .find_storage(&id)?
        .ok_or(StructureIntakeServiceError::SourceCollision)?;
    if storage.storage_model != "source_db"
        || storage.source_db_rel_path.as_deref()
            != Some(persistence_source::control::canonical_source_db_rel_path(&id).as_str())
        || storage.schema_version.as_deref()
            != Some(persistence_source::control::latest_source_schema_version())
        || if locator.definition.source_kind.requires_observation() {
            !matches!(
                storage.import_state.as_str(),
                "pending" | "importing" | "ready" | "ready_metadata"
            )
        } else {
            !matches!(storage.import_state.as_str(), "freezing" | "frozen")
        }
    {
        return Err(StructureIntakeServiceError::SourceCollision);
    }
    if locator.source_options.is_some() {
        let expected = source_storage(locator, &id);
        if storage.platform != expected.platform || storage.profile != expected.profile {
            return Err(StructureIntakeServiceError::SourceCollision);
        }
    }
    Ok(())
}

pub(super) fn revision_baseline(
    connection: &rusqlite::Connection,
    locator: &IntakeLocator,
) -> Result<Option<(SourceRevisionRef, SourceRevisionContent)>, StructureIntakeServiceError> {
    let input = &locator.definition.input;
    match SourceRevisionRepo::new(connection).current(&input.case_id, &input.source_id) {
        Ok(revision) if revision.1.acquisition_id == input.acquisition_id => Ok(Some(revision)),
        Ok(_) => Err(super::capture::input_changed()),
        Err(persistence_sqlite::DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn data_source(locator: &IntakeLocator) -> Result<DataSource, StructureIntakeServiceError> {
    let path = &locator.source_path;
    let kind = locator.kind();
    let evidence_size = if kind == DataSourceKind::LogicalDirectory {
        None
    } else {
        locator.snapshot.member_length(path)
    };
    Ok(DataSource {
        id: DataSourceId(locator.definition.input.source_id.clone()),
        name: path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or(StructureIntakeServiceError::InvalidLocator)?
            .into(),
        kind: kind.clone(),
        source_path: path.clone(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance {
            canonical_source_path: Some(path.clone()),
            reader_kind: Some(kind.to_string()),
            provenance_status: DataSourceProvenanceStatus::Recorded,
            evidence_size,
            ..DataSourceProvenance::unknown()
        },
    })
}

fn source_storage(locator: &IntakeLocator, id: &DataSourceId) -> DataSourceStorage {
    DataSourceStorage::source_db(
        &id.0,
        locator
            .source_options
            .as_ref()
            .map(|options| options.platform.as_storage_str()),
        locator
            .source_options
            .as_ref()
            .and_then(|options| options.profile.clone()),
    )
}
