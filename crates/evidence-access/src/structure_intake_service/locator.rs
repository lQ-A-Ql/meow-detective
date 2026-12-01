use std::path::PathBuf;

use crate::{datasource_service::LvmDiscoverySource, source_runtime::snapshot::SourceSnapshot};
use domain::{
    structure::{StructureBootstrapDefinition, StructureBootstrapSourceKind},
    DataSourceKind,
};
use persistence_sqlite::repositories::structure_intake_repo::StructureIntakeRecord;
use serde::{Deserialize, Serialize};

use super::StructureIntakeServiceError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct IntakeLocator {
    pub definition: StructureBootstrapDefinition,
    pub source_path: PathBuf,
    pub snapshot: SourceSnapshot,
}

impl IntakeLocator {
    pub fn from_record(
        record: &StructureIntakeRecord,
    ) -> Result<Self, StructureIntakeServiceError> {
        let value: Self = serde_json::from_str(&record.locator_json)?;
        if value.definition.input != record.input
            || value.definition.request_sha256 != record.request_sha256
            || !value.source_path.is_absolute()
            || value.snapshot.is_empty()
            || !value.snapshot.contains(&value.source_path)
        {
            return Err(StructureIntakeServiceError::InvalidLocator);
        }
        Ok(value)
    }

    pub fn kind(&self) -> Result<DataSourceKind, StructureIntakeServiceError> {
        source_kind(self.definition.source_kind)
    }

    pub fn current_snapshot(&self) -> Result<SourceSnapshot, StructureIntakeServiceError> {
        let source = LvmDiscoverySource::new(
            self.source_path
                .to_str()
                .ok_or(StructureIntakeServiceError::InvalidLocator)?,
            self.kind()?,
        );
        SourceSnapshot::capture_images(&[source]).map_err(super::capture::input_io)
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

pub(super) fn source_kind(
    kind: StructureBootstrapSourceKind,
) -> Result<DataSourceKind, StructureIntakeServiceError> {
    match kind {
        StructureBootstrapSourceKind::RawFile => Ok(DataSourceKind::Raw),
        StructureBootstrapSourceKind::E01File => Ok(DataSourceKind::E01),
        StructureBootstrapSourceKind::LocalDisk
        | StructureBootstrapSourceKind::LogicalDirectory => {
            Err(StructureIntakeServiceError::UnsupportedSource { kind })
        }
    }
}
