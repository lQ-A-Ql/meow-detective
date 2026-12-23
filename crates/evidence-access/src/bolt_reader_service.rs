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
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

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
    let permit = source_kernel::resources::global_pool().try_acquire(resources, None)?;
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
    staged_path: &Path,
    input_size: u64,
    input_sha256: [u8; 32],
    mode: BoltReadMode,
    cancel: &AtomicBool,
) -> Result<BoltRead, BoltReadError> {
    if cancel.load(Ordering::Acquire) {
        return Err(BoltReadError::Cancelled);
    }
    let mut request = profile::request(mode, input_size);
    if input_size > request.options.max_file_bytes {
        return Err(BoltReadError::InputLimit);
    }
    let resources = Resources {
        bytes: request.limits.memory_limit_bytes + request.options.max_output_bytes as u64,
        handles: 16,
        ..Resources::default()
    };
    let permit = source_kernel::resources::global_pool().try_acquire(resources, None)?;
    request.input_path = staged_path.to_path_buf();
    request.input_sha256 = input_sha256;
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
