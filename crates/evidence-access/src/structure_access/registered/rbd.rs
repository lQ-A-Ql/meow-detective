use std::{path::Path, sync::Arc};

use domain::structure::ReadOperationPlan;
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
    let reader = crate::ceph::build_derived_rbd_runtime_bound(
        connection,
        root,
        scope.clone(),
        Some(observations.clone()),
    )
    .and_then(|runtime| runtime.open_reader())
    .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?;
    Ok(Box::new(NativeProofReader::new(
        reader,
        scope.clone(),
        plan,
        observations,
    )?))
}
