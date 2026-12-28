use std::sync::atomic::AtomicBool;

use domain::bitlocker::BitLockerDictionaryBackend;
use volume_bitlocker::{BitLockerError, VolumeIdentity};
use zeroize::Zeroizing;

use crate::gpu::{GpuError, GpuWorkers};
use crate::parallel::{worker_count, BatchResult, DictionaryWorkers};

#[derive(Debug, thiserror::Error)]
pub enum DictionaryBackendError {
    #[error("BitLocker dictionary workers could not be started")]
    Workers(#[source] rayon::ThreadPoolBuildError),
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error(transparent)]
    Volume(#[from] BitLockerError),
}

pub struct DictionaryBackend(DictionaryBackendInner);

enum DictionaryBackendInner {
    Cpu(DictionaryWorkers),
    Gpu(Box<GpuWorkers>),
}

impl DictionaryBackend {
    pub fn new(
        mode: BitLockerDictionaryBackend,
        identities: &[VolumeIdentity],
    ) -> Result<Self, DictionaryBackendError> {
        let inner = match mode {
            BitLockerDictionaryBackend::Cpu => {
                DictionaryBackendInner::Cpu(DictionaryWorkers::new()?)
            }
            BitLockerDictionaryBackend::Gpu => {
                DictionaryBackendInner::Gpu(Box::new(GpuWorkers::new(identities)?))
            }
        };
        Ok(Self(inner))
    }

    pub fn batch_size(&self) -> usize {
        match &self.0 {
            DictionaryBackendInner::Cpu(_) => worker_count(usize::MAX).saturating_mul(4).max(1),
            DictionaryBackendInner::Gpu(_) => 2048,
        }
    }

    pub fn try_batch(
        &self,
        identities: &[VolumeIdentity],
        candidates: Vec<Zeroizing<String>>,
        cancel: &AtomicBool,
    ) -> Result<BatchResult, GpuError> {
        match &self.0 {
            DictionaryBackendInner::Cpu(workers) => {
                Ok(workers.try_batch(identities, candidates, cancel))
            }
            DictionaryBackendInner::Gpu(workers) => {
                workers.try_batch(identities, candidates, cancel)
            }
        }
    }
}
