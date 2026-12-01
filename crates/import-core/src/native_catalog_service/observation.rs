use domain::{
    structure::{AcquisitionId, SourceRevisionContent},
    DataSource, DataSourceKind,
};
use evidence_access::source_runtime::snapshot::SourceSnapshot;

use crate::import_pipeline::context::ImportJobContext;

use super::NativeCatalogError;

pub(super) struct CatalogObservation {
    snapshot: Option<SourceSnapshot>,
    sparse_size: Option<u64>,
}

impl CatalogObservation {
    pub(super) fn prepare(
        ctx: &ImportJobContext<'_>,
        source: &DataSource,
    ) -> Result<Self, NativeCatalogError> {
        let snapshot = match source.kind {
            DataSourceKind::AndroidSparse | DataSourceKind::LogicalArchive => Some(
                SourceSnapshot::capture(std::slice::from_ref(&source.source_path))?,
            ),
            _ => None,
        };
        let sparse_size = if source.kind == DataSourceKind::AndroidSparse {
            let reader = image_android::AndroidSparseReader::open(&source.source_path)
                .map_err(|error| transport::CommandError::parser(error.to_string()))?;
            if ctx.cancel_requested() {
                return Err(
                    transport::CommandError::cancelled("Catalog construction cancelled").into(),
                );
            }
            Some(reader.logical_size())
        } else {
            None
        };
        Ok(Self {
            snapshot,
            sparse_size,
        })
    }

    pub(super) fn revision_content(
        &self,
        acquisition: &AcquisitionId,
    ) -> Option<SourceRevisionContent> {
        self.sparse_size.map(|size| {
            SourceRevisionContent::observed(
                acquisition.clone(),
                size,
                self.snapshot
                    .as_ref()
                    .map(SourceSnapshot::metadata_identity),
            )
        })
    }

    pub(super) fn validate(&self) -> Result<(), NativeCatalogError> {
        if let Some(snapshot) = &self.snapshot {
            snapshot.validate()?;
        }
        Ok(())
    }
}
