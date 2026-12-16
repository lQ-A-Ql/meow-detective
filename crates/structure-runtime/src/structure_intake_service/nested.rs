use std::{path::Path, sync::Arc};

use domain::{structure::SourceCaptureRef, CaseId, DataSourceId, DataSourceKind, FileEntryId};
use evidence_core::{EvidenceReaderFactory, SharedReaderFactory};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::NestedEvidenceRepo;
use persistence_sqlite::repositories::NestedRangeLocator;
use persistence_sqlite::repositories::SourceRevisionRepo;
use serde::{Deserialize, Serialize};

use super::{capture::input_io, locator::IntakeLocator, StructureIntakeServiceError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct NestedAuthorization {
    parent: SourceCaptureRef,
    file_id: FileEntryId,
    file_revision: String,
    length: u64,
}

impl NestedAuthorization {
    pub(super) fn prepare(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_id: &CaseId,
        source_id: &DataSourceId,
        path: &Path,
    ) -> Result<Self, StructureIntakeServiceError> {
        let sources = DataSourceRepo::new(connection);
        if sources.case_id(source_id)? != *case_id
            || sources.source_kind(source_id)? != DataSourceKind::NestedRange
            || Path::new(&sources.source_path(source_id)?) != path
        {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        let range = NestedEvidenceRepo::new(connection)
            .find_range(source_id)?
            .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
        let revisions = SourceRevisionRepo::new(connection);
        let (reference, content) = revisions.current(&case_id.0, &range.parent_id.0)?;
        revisions.require_current(&reference)?;
        if revisions.inputs(&case_id.0, &source_id.0)? != std::slice::from_ref(&reference) {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        let parent = SourceCaptureRef::new(reference, content.acquisition_id)
            .map_err(|_| StructureIntakeServiceError::InvalidAuthorization)?;
        Ok(Self {
            parent,
            file_id: range.file_id,
            file_revision: range.revision,
            length: range.length,
        })
    }

    pub(super) fn factory(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        locator: &IntakeLocator,
    ) -> Result<SharedReaderFactory, StructureIntakeServiceError> {
        let case = CaseId(locator.definition.input.case_id.clone());
        let id = DataSourceId(locator.definition.input.source_id.clone());
        let actual = Self::prepare(connection, &case, &id, &locator.source_path)?;
        if actual != *self {
            return Err(super::capture::input_changed());
        }
        let expected = NestedRangeLocator {
            parent_id: DataSourceId(self.parent.source.source_id.clone()),
            file_id: self.file_id.clone(),
            revision: self.file_revision.clone(),
            length: self.length,
        };
        let factory =
            evidence_access::source_runtime::nested_range::NestedRangeFactory::for_source(
                connection, root, &case, &id,
            )
            .map_err(input_io)?;
        if NestedEvidenceRepo::new(connection).find_range(&id)? != Some(expected) {
            return Err(super::capture::input_changed());
        }
        factory.validate_snapshot().map_err(input_io)?;
        Ok(Arc::new(factory))
    }
}
