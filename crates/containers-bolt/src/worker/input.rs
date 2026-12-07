use crate::{BoltReadOptions, BoltWorkerInput, BoltWorkerLimits};
use prost::Message;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
};
use transport::proto::meow::worker::bolt::v1 as wire;

pub(super) fn request() -> Result<BoltWorkerInput, Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(128 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 128 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "request limit exceeded").into());
    }
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> Result<BoltWorkerInput, Box<dyn std::error::Error>> {
    let request = wire::ReadRequest::decode(bytes)?;
    let options = request
        .options
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "read options are required"))?;
    let limits = request.limits.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "resource limits are required")
    })?;
    let invalid = request.protocol_version != wire::ProtocolVersion::V1 as i32
        || request.request_id.is_empty()
        || request.request_id.len() > 128
        || request.input_path.len() > 64 * 1024
        || options.prefix.len() > 32
        || options.parent_suffix.len() > 32
        || options.record_keys.len() > 64
        || options.value_keys.len() > 64
        || request.input_size > options.max_file_bytes
        || options.max_file_bytes > 512 * 1024 * 1024
        || options.max_entries == 0
        || options.max_entries > 1_048_576
        || options.max_depth == 0
        || options.max_depth > 32
        || options.max_output_bytes == 0
        || options.max_output_bytes > 64 * 1024 * 1024
        || limits.memory_limit_bytes < 64 * 1024 * 1024
        || limits.memory_limit_bytes > 1024 * 1024 * 1024
        || limits.max_runtime_millis == 0
        || limits.max_runtime_millis > 60_000;
    if invalid {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid read request").into());
    }
    Ok(BoltWorkerInput {
        request_id: request.request_id,
        input_path: request.input_path.into(),
        input_size: request.input_size,
        input_sha256: request.input_sha256.try_into().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "input SHA-256 must contain 32 bytes",
            )
        })?,
        options: BoltReadOptions {
            prefix: options.prefix,
            record_keys: options.record_keys,
            value_keys: options.value_keys,
            parent_depth: options.parent_depth.map(|depth| depth as usize),
            bucket_parent_depth: options.bucket_parent_depth.map(|depth| depth as usize),
            parent_suffix: options.parent_suffix,
            include_buckets: options.include_buckets,
            max_file_bytes: options.max_file_bytes,
            max_entries: options.max_entries as usize,
            max_depth: options.max_depth as usize,
            max_output_bytes: usize::try_from(options.max_output_bytes)?,
        },
        limits: BoltWorkerLimits {
            memory_limit_bytes: limits.memory_limit_bytes,
            max_runtime_millis: limits.max_runtime_millis,
        },
    })
}

#[derive(Debug, thiserror::Error)]
pub(super) enum InputError {
    #[error("worker input content changed")]
    Changed,
    #[error("worker input could not be read")]
    Io(#[from] io::Error),
}

pub(super) fn verify_file(request: &BoltWorkerInput) -> Result<File, InputError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    let mut file = options.open(&request.input_path)?;
    #[cfg(unix)]
    file.lock_shared()?;
    if !file.metadata()?.is_file() || file.metadata()?.len() != request.input_size {
        return Err(InputError::Changed);
    }
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let actual: [u8; 32] = digest.finalize().into();
    if actual != request.input_sha256 {
        return Err(InputError::Changed);
    }
    Ok(file)
}
#[cfg(test)]
#[path = "../../tests/unit/worker/input.rs"]
mod tests;
