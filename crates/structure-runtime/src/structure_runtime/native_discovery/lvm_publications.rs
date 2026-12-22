use std::{collections::BTreeSet, sync::Mutex};

use source_kernel::resources::ResourceError;

use super::{NativePlanReference, NativeStoragePlan, RuntimeError};

#[derive(Default)]
pub(super) struct LvmPublications(Mutex<BTreeSet<String>>);

impl LvmPublications {
    pub(super) fn try_admit(
        &self,
        reference: &NativePlanReference,
    ) -> Result<Option<LvmPublication<'_>>, RuntimeError> {
        let NativeStoragePlan::Lvm(plan) = &reference.plan else {
            return Ok(None);
        };
        let inputs = reference
            .parents
            .iter()
            .map(|parent| parent.capture.source.clone())
            .collect::<Vec<_>>();
        let source = evidence_access::storage_pools::lvm_registered_source_id(
            &plan.vg_uuid,
            &plan.lv_uuid,
            &reference.fingerprint,
            &inputs,
        );
        self.try_admit_source(source).map(Some)
    }

    fn try_admit_source(&self, source: String) -> Result<LvmPublication<'_>, RuntimeError> {
        let mut active = self.0.lock().map_err(|_| super::state_error())?;
        if !active.insert(source.clone()) {
            return Err(super::super::run_resources::RunResourceError::Admission(
                ResourceError::Busy,
            )
            .into());
        }
        Ok(LvmPublication {
            publications: self,
            source,
        })
    }
}

pub(super) struct LvmPublication<'a> {
    publications: &'a LvmPublications,
    source: String,
}

impl Drop for LvmPublication<'_> {
    fn drop(&mut self) {
        self.publications
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.source);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_lvm_publications.rs"]
mod tests;
