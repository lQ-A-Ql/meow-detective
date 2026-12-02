use std::path::PathBuf;

use domain::{
    structure::{
        StructureBootstrapDefinition, StructureBootstrapSourceKind, StructureSourceImportOptions,
    },
    DataSourceKind,
};
use evidence_access::source_runtime::snapshot::SourceSnapshot;
use persistence_sqlite::repositories::structure_intake_repo::StructureIntakeRecord;
use serde::{Deserialize, Serialize};

use super::StructureIntakeServiceError;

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

    pub fn current_snapshot(&self) -> Result<SourceSnapshot, StructureIntakeServiceError> {
        super::admission::snapshot(self.definition.source_kind, &self.source_path)
    }

    pub fn validate_snapshot(&self) -> Result<(), StructureIntakeServiceError> {
        self.snapshot
            .validate()
            .map_err(super::capture::snapshot_io)?;
        if self.current_snapshot()? != self.snapshot {
            return Err(super::capture::input_changed());
        }
        Ok(())
    }
}
