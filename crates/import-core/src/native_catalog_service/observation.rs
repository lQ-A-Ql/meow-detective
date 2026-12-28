use domain::{
    structure::{AcquisitionId, SourceRevisionContent},
    DataSource, DataSourceKind,
};
use evidence_access::source_runtime::SourceSnapshot;
#[cfg(feature = "android")]
use evidence_access::structure_access as inspection;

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
        ctx.check_active()?;
        let (snapshot, sparse_size) = match source.kind {
            #[cfg(not(feature = "android"))]
            DataSourceKind::AndroidSparse => return Err(NativeCatalogError::UnsupportedSourceKind),
            #[cfg(feature = "android")]
            DataSourceKind::AndroidSparse => {
                let snapshot = SourceSnapshot::capture(std::slice::from_ref(&source.source_path))?;
                let size = inspection::sparse_logical_size(&source.source_path)?;
                ctx.check_active()?;
                (Some(snapshot), Some(size))
            }
            DataSourceKind::LogicalArchive => (
                Some(SourceSnapshot::capture(std::slice::from_ref(
                    &source.source_path,
                ))?),
                None,
            ),
            _ => (None, None),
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
