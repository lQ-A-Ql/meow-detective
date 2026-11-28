//! Read-only logical-volume reads through bounded native mapping windows.

mod window;

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use evidence_core::EvidenceReader;
use evidence_core::ReaderInfo;

use crate::pool::SharedReader;
use crate::read_plan::{
    NativeLvRange, NativeLvReadPlan, NativeLvReadPlanError, NativeLvReadPlanLimits,
};
use crate::{LvmError, LvmPool, LvmPoolPlan};
use window::{mapping_error, ReadPiece, ReadWindow};

/// Read-only access to a logical volume block device.
pub struct LvReader {
    /// Underlying PV readers in the same order as the VG metadata PV list.
    device_readers: Vec<SharedReader>,
    info: ReaderInfo,
    metadata: LvmPoolPlan,
    volume_index: usize,
    limits: NativeLvReadPlanLimits,
    window: ReadWindow,
    current_pos: u64,
    preferred_read_granularity: usize,
    _planning_memory: Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>,
}

impl LvReader {
    pub const MAX_WINDOW_BYTES: u64 = 1024 * 1024;
    pub const READ_PLAN_LIMITS: NativeLvReadPlanLimits = NativeLvReadPlanLimits {
        max_visits: NativeLvReadPlanLimits::STANDARD.max_visits,
        max_spans: 2048,
    };

    pub(crate) fn from_pool(
        pool: &LvmPool,
        index: usize,
        limits: NativeLvReadPlanLimits,
    ) -> Result<Self, LvmError> {
        let volume = pool
            .logical_volumes
            .get(index)
            .ok_or(LvmError::LvIndexOutOfRange {
                index,
                count: pool.logical_volumes.len(),
            })?;
        let metadata = pool.metadata_plan();
        let window_limits = NativeLvReadPlanLimits {
            max_spans: limits
                .max_spans
                .min((Self::MAX_WINDOW_BYTES / 512 + 1) as usize),
            ..limits
        };
        let planning_bytes = metadata.read_plan_memory_bound(window_limits)?;
        let planning_memory = pool
            .device_readers
            .first()
            .ok_or_else(|| std::io::Error::other("LVM reader has no physical source"))?
            .lock()
            .map_err(|_| std::io::Error::other("LVM physical source lock poisoned"))?
            .reserve_work(planning_bytes)?;
        metadata
            .plan_volume_read_with_limits(
                index,
                NativeLvRange::new(0, 0).map_err(|error| mapping_error(error, &volume.name))?,
                limits,
            )
            .map_err(|error| mapping_error(error, &volume.name))?;
        let mut preferred_read_granularity = 0;
        for source in &pool.device_readers {
            let reader = source.lock().map_err(|_| {
                LvmError::Io(std::io::Error::other("LVM physical source lock poisoned"))
            })?;
            reader.validate_read_scope()?;
            preferred_read_granularity =
                preferred_read_granularity.max(reader.preferred_read_granularity());
        }
        let info = ReaderInfo {
            path: std::path::PathBuf::from(format!("lvm://{}", volume.name)),
            size: volume.size_bytes,
            kind: "LVM2 Logical Volume".to_string(),
        };

        Ok(Self {
            device_readers: pool.device_readers.clone(),
            info,
            metadata,
            volume_index: index,
            limits,
            window: ReadWindow::empty(),
            current_pos: 0,
            preferred_read_granularity,
            _planning_memory: planning_memory,
        })
    }

    /// The bounded native plan currently cached; this is a plan, not an I/O trace.
    pub fn planned_window(&self) -> Option<&NativeLvReadPlan> {
        self.window.plan()
    }

    /// Resolve a bounded range in this reader's fixed native metadata view.
    pub fn plan_read_range(
        &self,
        requested: NativeLvRange,
    ) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
        let planning_bytes = self
            .metadata
            .read_plan_memory_bound(self.limits)
            .map_err(LvmError::Io)?;
        let _planning_memory = self.reserve_work(planning_bytes).map_err(LvmError::Io)?;
        self.metadata
            .plan_volume_read_with_limits(self.volume_index, requested, self.limits)
    }

    fn read_physical(&self, pv_index: usize, start: u64, output: &mut [u8]) -> std::io::Result<()> {
        let source = self.device_readers.get(pv_index).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "LVM mapping source is absent",
            )
        })?;
        let mut reader = source
            .lock()
            .map_err(|_| std::io::Error::other("LVM physical source lock poisoned"))?;
        let length = u64::try_from(output.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "LVM read length exceeds u64",
            )
        })?;
        let end = start.checked_add(length).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "LVM physical read range overflows",
            )
        })?;
        if end > reader.info().size {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "LVM read exceeds physical source",
            ));
        }
        reader.validate_read_scope()?;
        reader.seek(SeekFrom::Start(start))?;
        reader.read_exact(output)?;
        reader.validate_read_scope()
    }
    fn read_windowed(&mut self, mut output: &mut [u8]) -> std::io::Result<usize> {
        let mut completed = 0;
        while !output.is_empty() && self.current_pos < self.info.size {
            self.window.ensure(
                &self.metadata,
                self.volume_index,
                self.current_pos,
                self.info.size,
                self.limits,
            )?;
            let piece = self.window.select(self.current_pos, output.len())?;
            let count = piece.length();
            let (selected, remaining) = output.split_at_mut(count);
            match piece {
                ReadPiece::Physical {
                    pv_index, start, ..
                } => {
                    self.read_physical(pv_index, start, selected)?;
                }
                ReadPiece::Zero { .. } => {
                    self.validate_read_scope()?;
                    selected.fill(0);
                }
            }
            self.current_pos = self.current_pos.checked_add(count as u64).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "LVM read position overflows",
                )
            })?;
            completed += count;
            output = remaining;
        }
        Ok(completed)
    }
}

impl Read for LvReader {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let result = (|| {
            self.validate_read_scope()?;
            let completed = self.read_windowed(output)?;
            self.validate_read_scope()?;
            Ok(completed)
        })();
        if result.is_err() {
            output.fill(0);
        }
        result
    }
}

impl Seek for LvReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.current_pos = match pos {
            SeekFrom::Start(o) => o,
            SeekFrom::End(o) => {
                let abs = i128::from(self.info.size) + i128::from(o);
                if abs < 0 || abs > i128::from(u64::MAX) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "seek position is outside the u64 byte range",
                    ));
                }
                abs as u64
            }
            SeekFrom::Current(o) => {
                let abs = i128::from(self.current_pos) + i128::from(o);
                if abs < 0 || abs > i128::from(u64::MAX) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "seek position is outside the u64 byte range",
                    ));
                }
                abs as u64
            }
        };
        Ok(self.current_pos)
    }
}

impl EvidenceReader for LvReader {
    fn validate_read_scope(&self) -> std::io::Result<()> {
        for source in &self.device_readers {
            source
                .lock()
                .map_err(|_| std::io::Error::other("LVM physical source lock poisoned"))?
                .validate_read_scope()?;
        }
        Ok(())
    }

    fn reserve_work(
        &self,
        bytes: u64,
    ) -> std::io::Result<Option<std::sync::Arc<dyn evidence_core::reader::ReaderResourceHold>>>
    {
        self.device_readers
            .first()
            .ok_or_else(|| std::io::Error::other("LVM reader has no physical source"))?
            .lock()
            .map_err(|_| std::io::Error::other("LVM source lock poisoned"))?
            .reserve_work(bytes)
    }
    fn info(&self) -> &ReaderInfo {
        &self.info
    }

    fn preferred_read_granularity(&self) -> usize {
        self.preferred_read_granularity
    }
}
