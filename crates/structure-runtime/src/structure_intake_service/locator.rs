use std::path::PathBuf;

use domain::{
    structure::{
        StructureBootstrapDefinition, StructureBootstrapSourceKind, StructureSourceImportOptions,
    },
    DataSourceKind,
};
use evidence_access::source_runtime::SourceSnapshot;
use evidence_core::SharedReaderFactory;
use persistence_sqlite::repositories::StructureIntakeRecord;
use serde::{Deserialize, Serialize};

use super::StructureIntakeServiceError;

/// Classify only fresh, independent filesystem inputs. Registered sources,
/// composite sets and device-backed imports require exclusive case admission.
pub(crate) fn import_inputs(
    connection: &impl persistence_sqlite::CaseReadAccess,
    submission: &domain::structure::StructureSubmission,
) -> Result<import_core::pipeline::ImportInputs, StructureIntakeServiceError> {
    use domain::structure::StructureInputRef;
    use import_core::pipeline::ImportInputs;
    use persistence_sqlite::repositories::{StructureIntakeRepo, StructureIntakeState};

    let [StructureInputRef::Intake { intake }] = submission.inputs.as_slice() else {
        return Ok(ImportInputs::Exclusive);
    };
    if submission.resource_policy.cpu < 2
        || submission.import_options.as_ref().is_none_or(|options| {
            options
                .sources
                .iter()
                .any(|source| source.import_set.is_some())
        })
    {
        return Ok(ImportInputs::Exclusive);
    }
    let record = StructureIntakeRepo::new(connection)
        .find(&submission.case_id, &intake.ticket_id)?
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    if record.input != *intake {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    let locator = IntakeLocator::from_record(&record)?;
    if record.state != StructureIntakeState::Pending
        || record.owner_id.is_some()
        || !matches!(
            locator.definition.source_kind,
            StructureBootstrapSourceKind::RawFile
                | StructureBootstrapSourceKind::E01File
                | StructureBootstrapSourceKind::LogicalDirectory
        )
    {
        return Ok(ImportInputs::Exclusive);
    }
    Ok(ImportInputs::for_image(
        intake.source_id.clone(),
        &locator.snapshot,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct IntakeLocator {
    pub definition: StructureBootstrapDefinition,
    pub source_path: PathBuf,
    pub snapshot: SourceSnapshot,
    pub source_options: Option<StructureSourceImportOptions>,
    pub nested: Option<super::nested::NestedAuthorization>,
}

impl IntakeLocator {
    pub fn from_record(
        record: &StructureIntakeRecord,
    ) -> Result<Self, StructureIntakeServiceError> {
        let value: Self = serde_json::from_str(&record.locator_json)?;
        if value.definition.input != record.input
            || value.definition.request_sha256 != record.request_sha256
        {
            return Err(StructureIntakeServiceError::InvalidLocator);
        }
        match value.definition.source_kind {
            StructureBootstrapSourceKind::LocalDisk => {
                if !evidence_core::LocalDiskReader::is_supported_path(&value.source_path)
                    || !value.snapshot.is_empty()
                    || value.nested.is_some()
                {
                    return Err(StructureIntakeServiceError::InvalidLocator);
                }
            }
            StructureBootstrapSourceKind::NestedRange => {
                if value.nested.is_none() || !value.snapshot.is_empty() {
                    return Err(StructureIntakeServiceError::InvalidLocator);
                }
            }
            _ => {
                if !value.source_path.is_absolute()
                    || value.snapshot.is_empty()
                    || !value.snapshot.contains(&value.source_path)
                    || value.nested.is_some()
                {
                    return Err(StructureIntakeServiceError::InvalidLocator);
                }
            }
        }
        if let Some(options) = &value.source_options {
            options
                .validate()
                .map_err(|_| StructureIntakeServiceError::InvalidAuthorization)?;
            if options.source_id != value.definition.input.source_id
                || options.source_kind != value.kind()
            {
                return Err(StructureIntakeServiceError::InvalidAuthorization);
            }
        }
        Ok(value)
    }

    pub fn kind(&self) -> DataSourceKind {
        self.definition.source_kind.data_source_kind()
    }

    pub fn validate_metadata_snapshot(&self) -> Result<(), StructureIntakeServiceError> {
        self.snapshot
            .validate()
            .map_err(super::capture::snapshot_io)
    }

    pub fn validate_factory_snapshot(
        &self,
        factory: &SharedReaderFactory,
    ) -> Result<(), StructureIntakeServiceError> {
        factory
            .validate_snapshot()
            .map_err(super::capture::snapshot_io)?;
        let expected = self.snapshot.metadata_identity();
        if factory.metadata_identity() != Some(expected.as_str()) {
            return Err(super::capture::input_changed());
        }
        Ok(())
    }
}
