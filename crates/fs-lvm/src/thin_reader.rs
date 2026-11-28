use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, MutexGuard};

use evidence_core::{EvidenceReader, ReaderInfo};

use crate::error::{LvmError, Result};
use crate::thin::{
    mapping::{map_window, validate_device},
    ThinMetadata,
};

type SharedReader = Arc<Mutex<Box<dyn EvidenceReader>>>;

/// Read-only dm-thin virtual block device.
///
/// The reader resolves `(device_id, thin_block)` through the thin-pool
/// metadata btree on demand. Unmapped thin blocks read as zeroes, matching
/// dm-thin semantics without materializing the full mapping table in memory.
/// Snapshots whose unmapped blocks must fall back to an origin volume are
/// rejected by the pool admission layer before this reader is constructed.
pub struct ThinLvReader {
    metadata: ThinMetadata,
    data_reader: SharedReader,
    info: ReaderInfo,
    current_pos: u64,
    total_size: u64,
    device_id: u64,
    preferred_read_granularity: usize,
}

impl ThinLvReader {
    pub fn new(
        metadata: ThinMetadata,
        data_reader: Box<dyn EvidenceReader>,
        lv_name: String,
        total_size: u64,
        device_id: u64,
    ) -> Result<Self> {
        data_reader.validate_read_scope()?;
        let preferred_read_granularity = data_reader.preferred_read_granularity();
        validate_device(&metadata, total_size, device_id)?;
        data_reader.validate_read_scope()?;
        let info = ReaderInfo {
            path: std::path::PathBuf::from(format!("lvm+thin://{}", lv_name)),
            size: total_size,
            kind: "LVM2 Thin Logical Volume".to_string(),
        };

        Ok(Self {
            metadata,
            data_reader: Arc::new(Mutex::new(data_reader)),
            info,
            current_pos: 0,
            total_size,
            device_id,
            preferred_read_granularity,
        })
    }

    fn read_at(&self, mut logical_offset: u64, mut buf: &mut [u8]) -> std::io::Result<usize> {
        self.validate_read_scope()?;
        if logical_offset >= self.total_size {
            return Ok(0);
        }

        let mut total_read = 0usize;
        while !buf.is_empty() && logical_offset < self.total_size {
            let mut reader = lock_data_reader(&self.data_reader)?;
            reader.validate_read_scope()?;
            let window = map_window(
                &self.metadata,
                self.device_id,
                self.total_size,
                reader.info().size,
                logical_offset,
                u64::try_from(buf.len()).map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "thin read length exceeds u64",
                    )
                })?,
            )
            .map_err(mapping_io_error)?;
            let to_read = usize::try_from(window.length).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "thin mapping window exceeds host size",
                )
            })?;
            if to_read == 0 {
                break;
            }
            match window.data_offset {
                Some(data_offset) => {
                    reader.seek(SeekFrom::Start(data_offset))?;
                    reader.read_exact(&mut buf[..to_read])?;
                }
                None => {
                    buf[..to_read].fill(0);
                }
            }
            reader.validate_read_scope()?;
            drop(reader);
            self.metadata.validate_read_scope()?;
            total_read += to_read;
            logical_offset = logical_offset.checked_add(window.length).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "thin read position overflows u64",
                )
            })?;
            let (_, rest) = buf.split_at_mut(to_read);
            buf = rest;
        }

        Ok(total_read)
    }
}

impl Read for ThinLvReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.read_at(self.current_pos, buf)?;
        self.current_pos = self.current_pos.checked_add(read as u64).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "thin reader position overflows u64",
            )
        })?;
        Ok(read)
    }
}

impl Seek for ThinLvReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.current_pos = match pos {
            SeekFrom::Start(offset) => offset,
            SeekFrom::End(offset) => {
                checked_relative_seek(self.total_size, offset, "thin volume end-relative seek")?
            }
            SeekFrom::Current(offset) => checked_relative_seek(
                self.current_pos,
                offset,
                "thin volume current-relative seek",
            )?,
        };
        Ok(self.current_pos)
    }
}

impl EvidenceReader for ThinLvReader {
    fn validate_read_scope(&self) -> std::io::Result<()> {
        self.metadata.validate_read_scope()?;
        lock_data_reader(&self.data_reader)?.validate_read_scope()
    }

    fn reserve_work(
        &self,
        bytes: u64,
    ) -> std::io::Result<Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>> {
        self.validate_read_scope()?;
        lock_data_reader(&self.data_reader)?.reserve_work(bytes)
    }

    fn info(&self) -> &ReaderInfo {
        &self.info
    }

    fn preferred_read_granularity(&self) -> usize {
        self.preferred_read_granularity
    }
}

fn mapping_io_error(error: LvmError) -> std::io::Error {
    match error {
        LvmError::Io(error) => error,
        error => std::io::Error::new(std::io::ErrorKind::InvalidData, error),
    }
}

fn lock_data_reader(
    reader: &SharedReader,
) -> std::io::Result<MutexGuard<'_, Box<dyn EvidenceReader>>> {
    reader
        .lock()
        .map_err(|_| std::io::Error::other("thin data reader lock poisoned"))
}

fn checked_relative_seek(base: u64, offset: i64, context: &str) -> std::io::Result<u64> {
    let absolute = i128::from(base) + i128::from(offset);
    if absolute < 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{context} moves before start of thin volume"),
        ));
    }
    u64::try_from(absolute).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{context} exceeds thin volume address space"),
        )
    })
}
