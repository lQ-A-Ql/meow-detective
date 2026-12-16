use std::{path::Path, sync::Arc};

use domain::{structure::ReadOperationPlan, CaseId, DataSourceId};
use evidence_core::EvidenceReader;
use source_kernel::source_runtime::native_observation_log as observation_log;
use source_kernel::source_runtime::NativeProofReader;
use source_kernel::source_runtime::SourceReadScope;

use super::TargetAccessError;

pub(super) fn open(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    scope: &SourceReadScope,
    plan: Arc<ReadOperationPlan>,
) -> Result<Box<dyn EvidenceReader>, TargetAccessError> {
    let observations = observation_log()?;
    let reader = ceph_reconstruction::ceph_reconstruction::open_observed_derived_rbd_reader(
        connection,
        root,
        &CaseId(scope.source().case_id.clone()),
        &DataSourceId(scope.source().source_id.clone()),
        observations.clone(),
    )
    .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?;
    Ok(Box::new(NativeProofReader::new(
        reader,
        scope.clone(),
        plan,
        observations,
    )?))
}
