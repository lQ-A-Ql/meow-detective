use std::{
    collections::BTreeSet,
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, Mutex, MutexGuard},
};

use evidence_core::{reader::ReaderResourceHold, EvidenceReader, ReaderInfo};

use crate::read_plan::{
    MappingBudget, NativeLvRange, NativeLvReadPlanError, NativeLvReadPlanLimits,
};

struct State {
    budget: MappingBudget,
    reads: BTreeSet<(u64, u64)>,
}

pub(crate) struct ThinPlanState {
    inner: Mutex<State>,
    max_reads: usize,
}

impl ThinPlanState {
    pub(crate) fn new(limits: NativeLvReadPlanLimits) -> Result<Arc<Self>, NativeLvReadPlanError> {
        Ok(Arc::new(Self {
            inner: Mutex::new(State {
                budget: MappingBudget::new(limits)?,
                reads: BTreeSet::new(),
            }),
            max_reads: limits.max_spans,
        }))
    }

    pub(crate) fn with_budget<T>(
        &self,
        action: impl FnOnce(&mut MappingBudget) -> Result<T, NativeLvReadPlanError>,
    ) -> Result<T, NativeLvReadPlanError> {
        action(&mut self.lock()?.budget)
    }

    pub(crate) fn ranges(&self) -> Result<Vec<NativeLvRange>, NativeLvReadPlanError> {
        self.lock()?
            .reads
            .iter()
            .map(|&(start, length)| NativeLvRange::new(start, length))
            .collect()
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, NativeLvReadPlanError> {
        self.inner.lock().map_err(|_| {
            crate::LvmError::Io(io::Error::other("thin plan state lock poisoned")).into()
        })
    }

    fn record(&self, start: u64, length: u64) -> Result<(), NativeLvReadPlanError> {
        let mut state = self.lock()?;
        if !state.reads.contains(&(start, length)) {
            if state.reads.len() >= self.max_reads {
                return Err(NativeLvReadPlanError::SpanLimit {
                    required: state.reads.len() as u64 + 1,
                    limit: self.max_reads as u64,
                });
            }
            state.reads.insert((start, length));
        }
        Ok(())
    }
}

pub(crate) struct ThinPlanReader {
    inner: Box<dyn EvidenceReader>,
    state: Arc<ThinPlanState>,
    position: u64,
}

impl ThinPlanReader {
    pub(crate) fn new(inner: Box<dyn EvidenceReader>, state: Arc<ThinPlanState>) -> Self {
        Self {
            inner,
            state,
            position: 0,
        }
    }
}

impl Read for ThinPlanReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        self.state
            .with_budget(MappingBudget::visit)
            .map_err(plan_io)?;
        if bytes.len() > 4096 {
            return Err(plan_io(NativeLvReadPlanError::ReadBytesLimit {
                required: bytes.len() as u64,
                limit: 4096,
            }));
        }
        let count = self.inner.read(bytes)?;
        if count != 0 {
            self.state
                .record(self.position, count as u64)
                .map_err(plan_io)?;
        }
        self.position = self
            .position
            .checked_add(count as u64)
            .ok_or_else(|| plan_io(NativeLvReadPlanError::RangeOverflow))?;
        Ok(count)
    }
}

impl Seek for ThinPlanReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.position = self.inner.seek(target)?;
        Ok(self.position)
    }
}

impl EvidenceReader for ThinPlanReader {
    fn validate_read_scope(&self) -> io::Result<()> {
        self.inner.validate_read_scope()
    }

    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }

    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }

    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }
}

fn plan_io(error: NativeLvReadPlanError) -> io::Error {
    let kind = match error {
        NativeLvReadPlanError::TraversalLimit { .. }
        | NativeLvReadPlanError::SpanLimit { .. }
        | NativeLvReadPlanError::ReadBytesLimit { .. } => io::ErrorKind::OutOfMemory,
        _ => io::ErrorKind::InvalidData,
    };
    io::Error::new(kind, error)
}

pub(crate) fn plan_error(error: crate::LvmError) -> NativeLvReadPlanError {
    if let crate::LvmError::Io(error) = &error {
        if let Some(error) = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<NativeLvReadPlanError>())
        {
            match error {
                NativeLvReadPlanError::TraversalLimit { required, limit } => {
                    return NativeLvReadPlanError::TraversalLimit {
                        required: *required,
                        limit: *limit,
                    };
                }
                NativeLvReadPlanError::SpanLimit { required, limit } => {
                    return NativeLvReadPlanError::SpanLimit {
                        required: *required,
                        limit: *limit,
                    }
                }
                NativeLvReadPlanError::ReadBytesLimit { required, limit } => {
                    return NativeLvReadPlanError::ReadBytesLimit {
                        required: *required,
                        limit: *limit,
                    }
                }
                NativeLvReadPlanError::RangeOverflow => {
                    return NativeLvReadPlanError::RangeOverflow
                }
                _ => {}
            }
        }
    }
    error.into()
}
