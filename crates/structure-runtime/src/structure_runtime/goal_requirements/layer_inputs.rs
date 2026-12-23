use std::collections::BTreeSet;

use domain::{structure::SourceCaptureRef, DataSourceId, DataSourcePlatform};
use persistence_source::repositories::CephOsdRepo;
use persistence_sqlite::repositories::CephFsDerivedLineageRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;

use super::super::{LayerAnalysisProfile, RuntimeError};

pub(super) fn native_ids(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    capture: &SourceCaptureRef,
    profile: LayerAnalysisProfile,
) -> Result<BTreeSet<String>, RuntimeError> {
    let storage = DataSourceRepo::new(connection)
        .find_storage(&DataSourceId(capture.source.source_id.clone()))?
        .ok_or(RuntimeError::InvalidDefinition)?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok(BTreeSet::new());
    }
    let control = persistence_source::control::open_registered_source_db_read_only(
        connection,
        root,
        &DataSourceId(capture.source.source_id.clone()),
    )?;
    let available = match profile {
        LayerAnalysisProfile::CephOsdMetadata => !CephOsdRepo::new(&control)
            .find_by_data_source(&capture.source.source_id)?
            .is_empty(),
        LayerAnalysisProfile::CephFsNamespace => {
            return Ok(CephFsDerivedLineageRepo::new(connection)
                .find_by_data_source(&capture.source.source_id)?
                .map(|lineage| lineage.lineage.filesystem_identity)
                .into_iter()
                .collect());
        }
        LayerAnalysisProfile::KubernetesMetadata => {
            if storage.import_state == "ready" {
                let generation_identity =
                    super::super::analysis::generation_identity(connection, root, &capture.source)?;
                super::super::analysis::kubernetes_seed_available(
                    &control,
                    &capture.source.case_id,
                    &DataSourceId(capture.source.source_id.clone()),
                    &generation_identity,
                )?
            } else {
                false
            }
        }
        LayerAnalysisProfile::GuestLinuxArtifacts => {
            storage.import_state == "ready"
                && DataSourcePlatform::from_storage_str(Some(&storage.platform))
                    .map_err(|_| RuntimeError::InvalidDefinition)?
                    == DataSourcePlatform::Linux
        }
    };
    Ok(if available {
        BTreeSet::from([capture.source.source_id.clone()])
    } else {
        BTreeSet::new()
    })
}
