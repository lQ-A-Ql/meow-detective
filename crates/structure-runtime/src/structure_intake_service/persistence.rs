use domain::structure::{StructureBootstrapDefinition, StructureBootstrapObservationReceipt};
use persistence_source::repositories::SourceMetaRepo;
use persistence_source::SourceReadAccess;
use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use persistence_sqlite::CaseWriteSession;
use serde::{Deserialize, Serialize};

use super::{locator::IntakeLocator, StructureIntakeServiceError};

const DEFINITION_KEY: &str = "structure-bootstrap:definition:v1";
const OBSERVATION_RECEIPT_KEY: &str = "structure-bootstrap:observation-receipt:v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BootstrapAuthorization {
    locator: IntakeLocator,
}

pub(super) fn save_definition(
    control: &mut SourceWriteSession,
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
    control: &(impl SourceReadAccess + ?Sized),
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

pub(super) fn save_observation_receipt(
    control: &mut SourceWriteSession,
    receipt: &StructureBootstrapObservationReceipt,
) -> Result<(), StructureIntakeServiceError> {
    receipt.validate()?;
    let root = control
        .case_root()?
        .ok_or(StructureIntakeServiceError::CaseDirectoryMismatch)?;
    let mut case = CaseWriteSession::open_existing(&root.join("app.db"))?;
    case.with_immediate_tx(|owner_guard| {
        let input = &receipt.definition.input;
        let intake = StructureIntakeRepo::new(&*owner_guard)
            .find(&input.case_id, &input.ticket_id)?
            .ok_or(StructureIntakeServiceError::LostOwner)?;
        if intake.state != StructureIntakeState::Pending
            || intake.owner_id.as_deref() != Some(receipt.owner_id.as_str())
            || intake.input != *input
            || intake.request_sha256 != receipt.definition.request_sha256
        {
            return Err(StructureIntakeServiceError::LostOwner);
        }
        control.with_immediate_tx(|transaction| {
            let metadata = SourceMetaRepo::new(&*transaction);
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
            Ok(())
        })
    })
}

pub(super) fn load_observation_receipt(
    control: &(impl SourceReadAccess + ?Sized),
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
    control: &mut SourceWriteSession,
    key: &str,
    json: &str,
) -> Result<(), StructureIntakeServiceError> {
    control.with_immediate_tx(|transaction| {
        let repo = SourceMetaRepo::new(&*transaction);
        match repo.read(key)? {
            Some(stored) if stored != json => {
                return Err(StructureIntakeServiceError::SourceCollision);
            }
            Some(_) => {}
            None => repo.write(key, json)?,
        }
        Ok(())
    })
}
