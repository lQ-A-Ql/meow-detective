use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use super::{NativePlanReference, NativeStoragePlan, RuntimeError};

#[derive(Default)]
pub(super) struct LvmPublications(Arc<Mutex<BTreeSet<String>>>);

impl LvmPublications {
    pub(super) fn try_admit(
        &self,
        reference: &NativePlanReference,
    ) -> Result<Option<Box<dyn Send>>, RuntimeError> {
        let NativeStoragePlan::Lvm(plan) = &reference.plan else {
            return Ok(Some(Box::new(())));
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
        Ok(self
            .try_admit_source(source)?
            .map(|slot| Box::new(slot) as Box<dyn Send>))
    }

    fn try_admit_source(&self, source: String) -> Result<Option<LvmPublication>, RuntimeError> {
        let mut active = self.0.lock().map_err(|_| super::state_error())?;
        if !active.insert(source.clone()) {
            return Ok(None);
        }
        Ok(Some(LvmPublication {
            active: self.0.clone(),
            source,
        }))
    }
}

struct LvmPublication {
    active: Arc<Mutex<BTreeSet<String>>>,
    source: String,
}

impl Drop for LvmPublication {
    fn drop(&mut self) {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.source);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_lvm_publications.rs"]
mod tests;
