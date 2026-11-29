use std::{
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use evidence_core::{EvidenceReader, FileSystemReader, ReaderInfo};

use crate::{
    datasource_service::{ImageFilesystemCandidate, ImageFilesystemProbe},
    file_service::{open_source_filesystem, FileServiceError},
};

mod filesystem;

pub struct PreparedMdRaidFilesystem {
    device: Arc<Device>,
    probe: ImageFilesystemProbe,
}

struct Device {
    reader: Mutex<fs_lvm::mdraid::MdRaidReader>,
    info: ReaderInfo,
    snapshot: crate::source_runtime::snapshot::SourceSnapshot,
    _permit: source_kernel::resource_budget::ResourcePermit,
}

impl PreparedMdRaidFilesystem {
    pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Self, super::MdRaidPlanError> {
        let descriptor =
            crate::source_runtime::snapshot::SourceSnapshot::capture(&[path.to_path_buf()])?;
        let plan = super::read_mdraid_descriptor(path)?;
        let permit = source_kernel::resource_budget::global_pool()
            .acquire(
                source_kernel::resource_budget::Resources {
                    bytes: super::mdraid_reader_content_bytes(&plan),
                    ..Default::default()
                },
                None,
            )
            .map_err(source_kernel::resource_budget::ResourceError::into_io)?;
        let mut reader = super::open_mdraid_reader(&plan, cancel)?;
        let probe = super::filesystem::probe_reader(&mut reader, path)?;
        let info = reader.info().clone();
        descriptor.validate()?;
        plan.source_snapshot.validate()?;
        Ok(Self {
            device: Arc::new(Device {
                reader: Mutex::new(reader),
                info,
                snapshot: crate::source_runtime::snapshot::SourceSnapshot::merged(&[
                    plan.source_snapshot,
                    descriptor,
                ]),
                _permit: permit,
            }),
            probe,
        })
    }

    pub fn probe(&self) -> &ImageFilesystemProbe {
        &self.probe
    }

    pub fn filesystem(
        &self,
        candidate: &ImageFilesystemCandidate,
    ) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
        if !self.probe.candidates.contains(candidate) {
            return Err(FileServiceError::security(
                "prepared MD filesystem belongs to another candidate",
            ));
        }
        self.device.snapshot.validate()?;
        let inner = open_source_filesystem(
            Box::new(Cursor {
                device: self.device.clone(),
                position: 0,
            }),
            candidate,
        )?;
        Ok(Box::new(filesystem::Filesystem::new(
            inner,
            self.device.clone(),
        )))
    }
}

struct Cursor {
    device: Arc<Device>,
    position: u64,
}

impl Read for Cursor {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.validate_read_scope()?;
        let mut reader = self
            .device
            .reader
            .lock()
            .map_err(|_| io::Error::other("prepared MD reader lock poisoned"))?;
        reader.seek(SeekFrom::Start(self.position))?;
        let count = reader.read(output)?;
        self.position = self
            .position
            .checked_add(count as u64)
            .ok_or_else(|| io::Error::other("prepared MD position overflow"))?;
        Ok(count)
    }
}

impl Seek for Cursor {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let next = match position {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(delta) => i128::from(self.position) + i128::from(delta),
            SeekFrom::End(delta) => i128::from(self.device.info.size) + i128::from(delta),
        };
        self.position = u64::try_from(next)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid MD seek"))?;
        Ok(self.position)
    }
}

impl EvidenceReader for Cursor {
    fn info(&self) -> &ReaderInfo {
        &self.device.info
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.device.snapshot.validate()
    }
}
