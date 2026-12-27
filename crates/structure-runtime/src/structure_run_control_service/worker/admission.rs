use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

use domain::structure::{RunOwner, RunState};
use import_core::pipeline::{
    global_import_group_gate, ImportAdmission, ImportGroupGateError, ImportGroupLease, ImportInputs,
};
use persistence_sqlite::CaseWriteSession;

use super::{settle_queued, Result, StructureRunControlError, ValidatedRun};

pub(super) enum Admission {
    Wait(Duration),
    Scheduled(ImportInputs, ImportAdmission),
}

impl Admission {
    pub(super) fn acquire(
        self,
        connection: &mut CaseWriteSession,
        root: &Path,
        owner: &RunOwner,
        run: &ValidatedRun,
        cancel: &AtomicBool,
    ) -> Result<Option<ImportGroupLease>> {
        if run.submission.import_options.is_none() {
            return Ok(None);
        }
        let admission = match self {
            Self::Scheduled(inputs, admission) => {
                if admission.is_ok() && !matches!(inputs, ImportInputs::Exclusive) {
                    let current =
                        crate::structure_intake_service::import_inputs(connection, &run.submission)
                            .map_err(
                                crate::structure_run_service::StructureRunServiceError::from,
                            )?;
                    if inputs != current {
                        return Err(StructureRunControlError::Unavailable);
                    }
                }
                admission
            }
            Self::Wait(timeout) => {
                global_import_group_gate().acquire(&owner.key.case_id, cancel, timeout)
            }
        };
        match admission {
            Ok(lease) => Ok(Some(lease)),
            Err(ImportGroupGateError::Cancelled) => {
                settle_queued(connection, root, owner, run, RunState::Cancelled)?;
                Err(StructureRunControlError::Cancelled)
            }
            Err(ImportGroupGateError::TimedOut) => {
                settle_queued(connection, root, owner, run, RunState::Interrupted)?;
                Err(StructureRunControlError::ImportAdmissionTimeout)
            }
        }
    }
}
