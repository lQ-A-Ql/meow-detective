use std::{collections::VecDeque, path::Path};

use domain::structure::{
    SnapshotAnalysisReceipt, SourceRevisionRef, StructureAttemptRef, StructureResourcePolicy,
};
use persistence_source::analysis_results::{
    AnalysisResult, AnalysisResultScope, RecordedResultReader,
};
use source_kernel::resources::{current_pool, ResourceError, ResourcePermit, Resources};

use super::{saved_result_error, Result};
use crate::structure_intake_service::StructureIntakeServiceError;

const MAX_RESIDENT_READERS: u32 = 8;
// Case and source control sessions plus the analysis store.
const SESSION_HANDLES: u32 = 3;

struct Entry {
    source: SourceRevisionRef,
    attempt: StructureAttemptRef,
    scope: AnalysisResultScope,
    reader: RecordedResultReader,
    _permit: ResourcePermit,
}

pub(super) struct OutcomeReaders<'a> {
    root: &'a Path,
    capacity: usize,
    entries: VecDeque<Entry>,
}

impl<'a> OutcomeReaders<'a> {
    pub(super) fn new(root: &'a Path, policy: &StructureResourcePolicy) -> Self {
        Self {
            root,
            capacity: policy
                .active_work_items
                .min(policy.readers)
                .min(policy.handles / SESSION_HANDLES)
                .min(MAX_RESIDENT_READERS) as usize,
            entries: VecDeque::new(),
        }
    }

    pub(super) fn read(
        &mut self,
        receipt: &SnapshotAnalysisReceipt,
        scope: AnalysisResultScope,
    ) -> Result<AnalysisResult> {
        let cached = self
            .entries
            .iter()
            .position(|entry| {
                entry.source == receipt.source_revision
                    && entry.attempt == receipt.attempt
                    && entry.scope == scope
            })
            .and_then(|index| self.entries.remove(index));
        let entry = match cached {
            Some(entry) => entry,
            None => self.open(receipt, scope)?,
        };
        let result = entry.reader.read(&receipt.id).map_err(saved_result_error)?;
        if self.capacity > 0 {
            self.entries.push_back(entry);
        }
        Ok(result)
    }

    fn open(
        &mut self,
        receipt: &SnapshotAnalysisReceipt,
        scope: AnalysisResultScope,
    ) -> Result<Entry> {
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        let pool = current_pool();
        let reservation = Resources {
            readers: 1,
            handles: u64::from(SESSION_HANDLES),
            ..Default::default()
        };
        let permit = loop {
            match pool.try_acquire(reservation, None) {
                Ok(permit) => break permit,
                Err(ResourceError::Busy) if !self.entries.is_empty() => {
                    self.entries.pop_front();
                }
                Err(error) => return Err(StructureIntakeServiceError::Resource(error).into()),
            }
        };
        let reader =
            RecordedResultReader::open(self.root, &receipt.source_revision, &receipt.id, scope)
                .map_err(saved_result_error)?;
        Ok(Entry {
            source: receipt.source_revision.clone(),
            attempt: receipt.attempt.clone(),
            scope,
            reader,
            _permit: permit,
        })
    }
}
