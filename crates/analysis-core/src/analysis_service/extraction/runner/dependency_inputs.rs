use super::super::reader::{CandidateReadResult, CandidateSource};
use crate::analysis_service::{
    candidates::{normalize_evidence_path, EvidenceCandidate},
    MAX_ANALYSIS_SOURCE_BYTES,
};
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;
use std::{collections::BTreeMap, io::Cursor, sync::Arc};

pub(super) type InputKey = (String, Option<usize>, String);

pub(super) fn key(candidate: &EvidenceCandidate) -> InputKey {
    (
        candidate.data_source_id.clone(),
        candidate.partition_index,
        candidate.file_id.0.clone(),
    )
}

struct BufferedInput {
    bytes: Vec<u8>,
    _permit: ResourcePermit,
}

#[derive(Clone)]
struct SharedInput(Arc<BufferedInput>);

impl AsRef<[u8]> for SharedInput {
    fn as_ref(&self) -> &[u8] {
        &self.0.bytes
    }
}

pub(super) fn reuse<F>(mut read: F) -> impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let mut inputs = BTreeMap::<InputKey, SharedInput>::new();
    let mut retained = 0usize;
    move |candidate, limit| {
        let cacheable = candidate.size <= limit as u64
            && super::dependency_identity::is_dependency_path(&normalize_evidence_path(
                &candidate.path,
            ));
        let key = key(candidate);
        if let Some(input) = cacheable.then(|| inputs.get(&key)).flatten() {
            return Ok(CandidateSource::Reader(Box::new(Cursor::new(
                input.clone(),
            ))));
        }
        let source = match read(candidate, limit)? {
            CandidateSource::Deferred(open) => open()?,
            source => source,
        };
        if !cacheable {
            return Ok(source);
        }
        let CandidateSource::Bytes(bytes) = source else {
            return Ok(source);
        };
        if bytes.len() as u64 != candidate.size
            || bytes.capacity() > MAX_ANALYSIS_SOURCE_BYTES.saturating_sub(retained)
        {
            return Ok(CandidateSource::Bytes(bytes));
        }
        let permit = match global_pool().try_acquire(
            Resources {
                bytes: bytes.capacity() as u64,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy | ResourceError::Limit { .. }) => {
                return Ok(CandidateSource::Bytes(bytes));
            }
            Err(error) => return Err(error.into_io().into()),
        };
        retained += bytes.capacity();
        let input = SharedInput(Arc::new(BufferedInput {
            bytes,
            _permit: permit,
        }));
        inputs.insert(key, input.clone());
        Ok(CandidateSource::Reader(Box::new(Cursor::new(input))))
    }
}
