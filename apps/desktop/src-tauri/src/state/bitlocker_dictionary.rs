use std::collections::HashMap;
use std::sync::Mutex;

use domain::bitlocker::{
    BitLockerDictionaryAttack, BitLockerDictionaryBackend, BitLockerDictionaryPhase,
};
use domain::structure::{SourceBinding, SourceRevisionRef};

#[derive(Default)]
pub struct BitLockerDictionaryAttackRegistry {
    states: Mutex<HashMap<(String, String, u32), Entry>>,
}

struct Entry {
    status: BitLockerDictionaryAttack,
    registered: bool,
}

impl BitLockerDictionaryAttackRegistry {
    pub fn admit(
        &self,
        binding: SourceBinding,
        partition_index: u32,
        backend: BitLockerDictionaryBackend,
        total_bytes: u64,
    ) -> Option<BitLockerDictionaryAttack> {
        let revision = &binding.capture().source;
        let key = (
            revision.case_id.clone(),
            revision.source_id.clone(),
            partition_index,
        );
        let mut states = self
            .states
            .lock()
            .expect("dictionary registry lock poisoned");
        if states
            .get(&key)
            .is_some_and(|entry| !entry.status.phase.is_terminal())
        {
            return None;
        }
        let state = BitLockerDictionaryAttack {
            task_id: format!("bitlocker-dictionary:{}", uuid::Uuid::new_v4()),
            binding,
            partition_index,
            phase: BitLockerDictionaryPhase::Queued,
            backend,
            tested_candidates: 0,
            bytes_processed: 0,
            total_bytes,
            error: None,
        };
        states.insert(
            key,
            Entry {
                status: state.clone(),
                registered: false,
            },
        );
        Some(state)
    }

    pub fn get(
        &self,
        task_id: &str,
        revision: &SourceRevisionRef,
    ) -> Option<BitLockerDictionaryAttack> {
        self.states
            .lock()
            .expect("dictionary registry lock poisoned")
            .values()
            .find(|entry| {
                entry.status.task_id == task_id
                    && &entry.status.binding.capture().source == revision
            })
            .map(|entry| entry.status.clone())
    }

    pub fn registered(&self, task_id: &str) -> bool {
        let mut states = self
            .states
            .lock()
            .expect("dictionary registry lock poisoned");
        let Some(entry) = states
            .values_mut()
            .find(|entry| entry.status.task_id == task_id)
        else {
            return false;
        };
        entry.registered = true;
        entry.status.phase == BitLockerDictionaryPhase::Cancelling
    }

    pub fn progress(
        &self,
        task_id: &str,
        tested_candidates: u64,
        bytes_processed: u64,
        total_bytes: u64,
    ) -> bool {
        let mut states = self
            .states
            .lock()
            .expect("dictionary registry lock poisoned");
        let Some(entry) = states
            .values_mut()
            .find(|entry| entry.status.task_id == task_id)
        else {
            return false;
        };
        let state = &mut entry.status;
        if state.phase.is_terminal() {
            return false;
        }
        if state.phase != BitLockerDictionaryPhase::Cancelling {
            state.phase = BitLockerDictionaryPhase::Running;
        }
        state.tested_candidates = tested_candidates;
        state.bytes_processed = bytes_processed;
        state.total_bytes = total_bytes;
        true
    }

    pub fn finish(
        &self,
        task_id: &str,
        phase: BitLockerDictionaryPhase,
        progress: Option<(u64, u64, u64)>,
        error: Option<String>,
    ) -> bool {
        assert!(
            phase.is_terminal(),
            "dictionary completion requires a terminal phase"
        );
        let mut states = self
            .states
            .lock()
            .expect("dictionary registry lock poisoned");
        let Some(entry) = states
            .values_mut()
            .find(|entry| entry.status.task_id == task_id)
        else {
            return false;
        };
        let state = &mut entry.status;
        if state.phase.is_terminal() {
            return false;
        }
        state.phase = phase;
        if let Some((tested, processed, total)) = progress {
            state.tested_candidates = tested;
            state.bytes_processed = processed;
            state.total_bytes = total;
        }
        state.error = error;
        true
    }

    pub fn request_cancel(&self, task_id: &str, revision: &SourceRevisionRef) -> bool {
        let mut states = self
            .states
            .lock()
            .expect("dictionary registry lock poisoned");
        let Some(entry) = states.values_mut().find(|entry| {
            entry.status.task_id == task_id && &entry.status.binding.capture().source == revision
        }) else {
            return false;
        };
        let state = &mut entry.status;
        if state.phase.is_terminal() {
            return false;
        }
        state.phase = BitLockerDictionaryPhase::Cancelling;
        true
    }

    pub fn reconcile_volume(
        &self,
        revision: &SourceRevisionRef,
        partition_index: u32,
        is_running: impl FnOnce(&str) -> bool,
    ) -> Option<BitLockerDictionaryAttack> {
        let mut states = self
            .states
            .lock()
            .expect("dictionary registry lock poisoned");
        let entry = states.get_mut(&(
            revision.case_id.clone(),
            revision.source_id.clone(),
            partition_index,
        ))?;
        let state = &mut entry.status;
        if &state.binding.capture().source != revision {
            return None;
        }
        if entry.registered && !state.phase.is_terminal() && !is_running(&state.task_id) {
            if state.phase == BitLockerDictionaryPhase::Cancelling {
                state.phase = BitLockerDictionaryPhase::Cancelled;
            } else {
                state.phase = BitLockerDictionaryPhase::Failed;
                state.error = Some("BITLOCKER_DICTIONARY_TASK_FAILED".into());
            }
        }
        Some(state.clone())
    }
}
