use domain::structure::{
    StructureBootstrapDefinition, StructureBootstrapObservationReceipt, StructureBootstrapReceipt,
};
use persistence_sqlite::repositories::{
    source_meta_repo::SourceMetaRepo,
    structure_intake_repo::{StructureIntakeRepo, StructureIntakeState},
};
use serde::{Deserialize, Serialize};

use super::{locator::IntakeLocator, StructureIntakeServiceError};

const DEFINITION_KEY: &str = "structure-bootstrap:definition:v1";
const RECEIPT_KEY: &str = "structure-bootstrap:receipt:v1";
const OBSERVATION_RECEIPT_KEY: &str = "structure-bootstrap:observation-receipt:v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BootstrapAuthorization {
    locator: IntakeLocator,
}

pub(super) fn save_definition(
    control: &rusqlite::Connection,
    locator: &IntakeLocator,
) -> Result<(), StructureIntakeServiceError> {
    immutable_write(
        control,
        DEFINITION_KEY,
        &serde_json::to_string(&BootstrapAuthorization {
            locator: locator.clone(),
        })?,
    )
}

pub(super) fn require_definition(
    control: &rusqlite::Connection,
    locator: &IntakeLocator,
) -> Result<(), StructureIntakeServiceError> {
    let stored = SourceMetaRepo::new(control)
        .read(DEFINITION_KEY)?
        .ok_or(StructureIntakeServiceError::SourceCollision)?;
    let stored: BootstrapAuthorization = serde_json::from_str(&stored)?;
    if stored.locator != *locator {
        return Err(StructureIntakeServiceError::SourceCollision);
    }
    Ok(())
}

pub(super) fn save_receipt(
    control: &rusqlite::Connection,
    receipt: &StructureBootstrapReceipt,
) -> Result<(), StructureIntakeServiceError> {
    let root = persistence_sqlite::case_root_from_connection(control)?
        .ok_or(StructureIntakeServiceError::CaseDirectoryMismatch)?;
    let case = persistence_sqlite::open_existing(&root.join("app.db"))?;
    let owner_guard =
        rusqlite::Transaction::new_unchecked(&case, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let input = &receipt.definition.input;
    let intake = StructureIntakeRepo::new(&case)
        .find(&input.case_id, &input.ticket_id)?
        .ok_or(StructureIntakeServiceError::LostOwner)?;
    if intake.state != StructureIntakeState::Pending
        || intake.owner_id.as_deref() != Some(receipt.owner_id.as_str())
        || intake.input != *input
        || intake.request_sha256 != receipt.definition.request_sha256
    {
        return Err(StructureIntakeServiceError::LostOwner);
    }
    let transaction =
        rusqlite::Transaction::new_unchecked(control, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let metadata = SourceMetaRepo::new(control);
    if let Some(prior) = metadata.read(RECEIPT_KEY)? {
        let prior: StructureBootstrapReceipt = serde_json::from_str(&prior)?;
        if prior != *receipt
            && (prior.owner_id == receipt.owner_id
                || prior.definition != receipt.definition
                || prior.capture != receipt.capture
                || prior.logical != receipt.logical
                || prior.physical != receipt.physical)
        {
            return Err(StructureIntakeServiceError::SourceCollision);
        }
    }
    metadata.write(RECEIPT_KEY, &serde_json::to_string(receipt)?)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    owner_guard
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}

pub(super) fn load_receipt(
    control: &rusqlite::Connection,
    definition: &StructureBootstrapDefinition,
) -> Result<StructureBootstrapReceipt, StructureIntakeServiceError> {
    let json = SourceMetaRepo::new(control)
        .read(RECEIPT_KEY)?
        .ok_or(StructureIntakeServiceError::IncompleteResult)?;
    let receipt: StructureBootstrapReceipt = serde_json::from_str(&json)?;
    if receipt.definition != *definition {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    Ok(receipt)
}

pub(super) fn save_observation_receipt(
    control: &rusqlite::Connection,
    receipt: &StructureBootstrapObservationReceipt,
) -> Result<(), StructureIntakeServiceError> {
    receipt.validate()?;
    let root = persistence_sqlite::case_root_from_connection(control)?
        .ok_or(StructureIntakeServiceError::CaseDirectoryMismatch)?;
    let case = persistence_sqlite::open_existing(&root.join("app.db"))?;
    let owner_guard =
        rusqlite::Transaction::new_unchecked(&case, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let input = &receipt.definition.input;
    let intake = StructureIntakeRepo::new(&case)
        .find(&input.case_id, &input.ticket_id)?
        .ok_or(StructureIntakeServiceError::LostOwner)?;
    if intake.state != StructureIntakeState::Pending
        || intake.owner_id.as_deref() != Some(receipt.owner_id.as_str())
        || intake.input != *input
        || intake.request_sha256 != receipt.definition.request_sha256
    {
        return Err(StructureIntakeServiceError::LostOwner);
    }
    let transaction =
        rusqlite::Transaction::new_unchecked(control, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let metadata = SourceMetaRepo::new(control);
    if let Some(prior) = metadata.read(OBSERVATION_RECEIPT_KEY)? {
        let prior: StructureBootstrapObservationReceipt = serde_json::from_str(&prior)?;
        if prior != *receipt
            && (prior.owner_id == receipt.owner_id
                || prior.definition != receipt.definition
                || prior.capture != receipt.capture
                || prior.content != receipt.content)
        {
            return Err(StructureIntakeServiceError::SourceCollision);
        }
    }
    metadata.write(OBSERVATION_RECEIPT_KEY, &serde_json::to_string(receipt)?)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    owner_guard
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}

pub(super) fn load_observation_receipt(
    control: &rusqlite::Connection,
    definition: &StructureBootstrapDefinition,
) -> Result<StructureBootstrapObservationReceipt, StructureIntakeServiceError> {
    let json = SourceMetaRepo::new(control)
        .read(OBSERVATION_RECEIPT_KEY)?
        .ok_or(StructureIntakeServiceError::IncompleteResult)?;
    let receipt: StructureBootstrapObservationReceipt = serde_json::from_str(&json)?;
    if receipt.definition != *definition {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    Ok(receipt)
}

fn immutable_write(
    control: &rusqlite::Connection,
    key: &str,
    json: &str,
) -> Result<(), StructureIntakeServiceError> {
    let transaction =
        rusqlite::Transaction::new_unchecked(control, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let repo = SourceMetaRepo::new(control);
    match repo.read(key)? {
        Some(stored) if stored != json => {
            return Err(StructureIntakeServiceError::SourceCollision);
        }
        Some(_) => {}
        None => repo.write(key, json)?,
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
