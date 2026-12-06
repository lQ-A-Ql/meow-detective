use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
};

use domain::structure::{ByteRange, NativeReadObservation, SourceRevisionRef};

use super::{EvidenceReader, ReaderInfo, ReaderResourceHold};

#[derive(Clone)]
pub struct NativeReadLog {
    state: Arc<Mutex<ObservationState>>,
    _reservation: Arc<dyn ReaderResourceHold>,
}

struct ObservationState {
    records: Vec<NativeReadObservation>,
    limit: usize,
}

impl NativeReadLog {
    pub fn new(limit: usize, reservation: Arc<dyn ReaderResourceHold>) -> Self {
        Self {
            state: Arc::new(Mutex::new(ObservationState {
                records: vec![],
                limit,
            })),
            _reservation: reservation,
        }
    }

    pub fn record(&self, observation: NativeReadObservation) -> io::Result<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("native observation lock poisoned"))?;
        if state.records.len() >= state.limit {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "native read observation limit exceeded",
            ));
        }
        state.records.push(observation);
        Ok(())
    }

    pub fn take(&self) -> io::Result<Vec<NativeReadObservation>> {
        Ok(std::mem::take(
            &mut self
                .state
                .lock()
                .map_err(|_| io::Error::other("native observation lock poisoned"))?
                .records,
        ))
    }

    pub fn wrap(
        &self,
        inner: Box<dyn EvidenceReader>,
        source: SourceRevisionRef,
        native_identity: String,
    ) -> Box<dyn EvidenceReader> {
        Box::new(ObservedDevice {
            inner,
            log: self.clone(),
            source,
            native_identity,
            position: 0,
        })
    }
}

struct ObservedDevice {
    inner: Box<dyn EvidenceReader>,
    log: NativeReadLog,
    source: SourceRevisionRef,
    native_identity: String,
    position: u64,
}

impl Read for ObservedDevice {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let range = ByteRange::new(self.position, output.len() as u64).map_err(io::Error::other)?;
        let result = self.inner.read(output);
        let count = result.as_ref().copied().unwrap_or(0);
        self.log.record(NativeReadObservation::Device {
            source: self.source.clone(),
            native_identity: self.native_identity.clone(),
            range,
            bytes_read: count as u64,
            error_kind: result
                .as_ref()
                .err()
                .map(|error| format!("{:?}", error.kind())),
        })?;
        self.position += count as u64;
        result
    }
}

impl Seek for ObservedDevice {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.position = self.inner.seek(position)?;
        Ok(self.position)
    }
}

impl EvidenceReader for ObservedDevice {
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.inner.validate_read_scope()
    }
    fn read_metrics(&self) -> super::EvidenceReadMetrics {
        self.inner.read_metrics()
    }
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }
}
