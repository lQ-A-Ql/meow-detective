//! Lifecycle and resource admission for read-only Bolt worker requests.
mod error;
mod job;
mod pipes;
mod process;
mod profile;
mod validation;

#[cfg(feature = "bolt-worker")]
pub use containers_bolt::worker_exit_code as bolt_worker_exit_code;
pub use containers_bolt::BoltReadReport;
pub use error::BoltReadError;
pub use profile::BoltReadMode;
use sha2::{Digest, Sha256};
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;
use std::{
    io::{Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const STAGE_CHUNK_BYTES: usize = 64 * 1024;

/// Opaque RAII handle for a staged Bolt input file created via streaming read.
/// The underlying path and digest remain private so callers cannot substitute
/// an unverified file; the worker still performs independent verification.
pub struct StagedBoltFile {
    path: tempfile::TempPath,
    input_size: u64,
    input_sha256: [u8; 32],
}

impl StagedBoltFile {
    pub fn input_size(&self) -> u64 {
        self.input_size
    }

    pub fn input_sha256_hex(&self) -> String {
        hex::encode(self.input_sha256)
    }

    pub fn stage_from_reader(
        workspace: &Path,
        reader: &mut dyn Read,
        expected_size: u64,
        max_bytes: u64,
        cancel: &AtomicBool,
    ) -> Result<Self, BoltReadError> {
        if cancel.load(Ordering::Acquire) {
            return Err(BoltReadError::Cancelled);
        }
        if expected_size > max_bytes {
            return Err(BoltReadError::InputLimit);
        }
        std::fs::create_dir_all(workspace)?;
        let mut staged = tempfile::NamedTempFile::new_in(workspace)?;
        let mut buf = [0u8; STAGE_CHUNK_BYTES];
        let mut hasher = Sha256::new();
        let mut total_read = 0u64;
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(BoltReadError::Cancelled);
            }
            let count = reader.read(&mut buf)?;
            if count == 0 {
                break;
            }
            total_read = total_read
                .checked_add(count as u64)
                .ok_or(BoltReadError::InputLimit)?;
            if total_read > expected_size {
                return Err(BoltReadError::InputLimit);
            }
            staged.write_all(&buf[..count])?;
            hasher.update(&buf[..count]);
        }
        if total_read != expected_size {
            return Err(BoltReadError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "staged Bolt input truncated",
            )));
        }
        staged.flush()?;
        Ok(Self {
            path: staged.into_temp_path(),
            input_size: total_read,
            input_sha256: hasher.finalize().into(),
        })
    }
}

fn acquire_bolt_permit(
    resources: Resources,
    cancel: &AtomicBool,
) -> Result<ResourcePermit, BoltReadError> {
    source_kernel::resources::global_pool()
        .acquire_blocking(resources, cancel)
        .map_err(|error| match error {
            source_kernel::resources::ResourceError::Cancelled => BoltReadError::Cancelled,
            other => BoltReadError::Budget(other),
        })
}

pub fn register_host_worker(path: std::path::PathBuf) -> Result<(), BoltReadError> {
    process::register_host_worker(path)
}

pub struct BoltRead {
    report: BoltReadReport,
    _permit: ResourcePermit,
}

impl BoltRead {
    pub fn report(&self) -> &BoltReadReport {
        &self.report
    }
}

pub fn decode(
    workspace: &Path,
    bytes: &[u8],
    mode: BoltReadMode,
    cancel: &AtomicBool,
) -> Result<BoltRead, BoltReadError> {
    if cancel.load(Ordering::Acquire) {
        return Err(BoltReadError::Cancelled);
    }
    let mut request = profile::request(mode, bytes.len() as u64);
    if bytes.len() as u64 > request.options.max_file_bytes {
        return Err(BoltReadError::InputLimit);
    }
    let resources = Resources {
        bytes: request.limits.memory_limit_bytes
            + request.options.max_output_bytes as u64
            + bytes.len() as u64,
        handles: 16,
        ..Resources::default()
    };
    let permit = acquire_bolt_permit(resources, cancel)?;
    std::fs::create_dir_all(workspace)?;
    let mut copy = tempfile::NamedTempFile::new_in(workspace)?;
    copy.write_all(bytes)?;
    copy.flush()?;
    let path = copy.into_temp_path();
    request.input_path = path.to_path_buf();
    request.input_sha256 = Sha256::digest(bytes).into();
    if cancel.load(Ordering::Acquire) {
        return Err(BoltReadError::Cancelled);
    }
    let report = process::execute(&request, cancel)?;
    let retained = validation::retained_bytes(&report).saturating_add(bytes.len() as u64);
    let permit = permit.shrink(Resources {
        bytes: retained,
        ..Resources::default()
    })?;
    Ok(BoltRead {
        report,
        _permit: permit,
    })
}

pub fn decode_staged_file(
    staged: &StagedBoltFile,
    mode: BoltReadMode,
    cancel: &AtomicBool,
) -> Result<BoltRead, BoltReadError> {
    if cancel.load(Ordering::Acquire) {
        return Err(BoltReadError::Cancelled);
    }
    let mut request = profile::request(mode, staged.input_size);
    if staged.input_size > request.options.max_file_bytes {
        return Err(BoltReadError::InputLimit);
    }
    let resources = Resources {
        bytes: request.limits.memory_limit_bytes + request.options.max_output_bytes as u64,
        handles: 16,
        ..Resources::default()
    };
    let permit = acquire_bolt_permit(resources, cancel)?;
    request.input_path = staged.path.to_path_buf();
    request.input_sha256 = staged.input_sha256;
    if cancel.load(Ordering::Acquire) {
        return Err(BoltReadError::Cancelled);
    }
    let report = process::execute(&request, cancel)?;
    let retained = validation::retained_bytes(&report);
    let permit = permit.shrink(Resources {
        bytes: retained,
        ..Resources::default()
    })?;
    Ok(BoltRead {
        report,
        _permit: permit,
    })
}
