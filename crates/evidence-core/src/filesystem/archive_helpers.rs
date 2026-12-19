use flate2::read::MultiGzDecoder;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use super::archive_index::MAX_ENTRY_SIZE;
use super::{archive_readers::BoundedFileReader, read_control::ReadControl};

pub(super) fn gzip_stream_looks_like_tar(path: &Path, control: &ReadControl) -> io::Result<bool> {
    control.check()?;
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut decoder = MultiGzDecoder::new(BoundedFileReader::new(file, length, control.clone()));
    let mut header = [0u8; 512];
    let count = control.read(&mut decoder, &mut header)?;
    if count < 265 {
        return Ok(false);
    }
    if &header[257..262] == b"ustar" {
        return Ok(true);
    }
    Ok(tar_checksum_valid(&header))
}

fn tar_checksum_valid(header: &[u8; 512]) -> bool {
    let stored = std::str::from_utf8(&header[148..156])
        .ok()
        .and_then(|value| u64::from_str_radix(value.trim_matches('\0').trim(), 8).ok());
    let Some(stored) = stored else {
        return false;
    };
    let sum = header.iter().enumerate().fold(0u64, |sum, (index, byte)| {
        sum + if (148..156).contains(&index) {
            b' ' as u64
        } else {
            *byte as u64
        }
    });
    sum == stored
}

pub(super) fn gzip_size(path: &Path, control: &ReadControl) -> io::Result<u64> {
    control.check()?;
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut decoder = InflatedLimit::new(
        MultiGzDecoder::new(BoundedFileReader::new(file, length, control.clone())),
        MAX_ENTRY_SIZE,
        control.clone(),
    );
    let mut buffer = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        let read = decoder
            .read(&mut buffer)
            .map_err(|error| archive_error(error, "invalid gzip payload"))?;
        if read == 0 {
            return Ok(total);
        }
        total = total.saturating_add(read as u64);
    }
}

pub(super) struct InflatedLimit<R> {
    inner: R,
    total: u64,
    limit: u64,
    control: ReadControl,
}

impl<R> InflatedLimit<R> {
    pub(super) fn new(inner: R, limit: u64, control: ReadControl) -> Self {
        Self {
            inner,
            total: 0,
            limit,
            control,
        }
    }
}

impl<R: Read> Read for InflatedLimit<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            self.control.check()?;
            return Ok(0);
        }
        if self.total >= self.limit {
            let mut probe = [0u8; 1];
            return match self.control.read(&mut self.inner, &mut probe)? {
                0 => Ok(0),
                _ => Err(invalid_data(
                    "archive decompressed size exceeds the global limit",
                )),
            };
        }
        let remaining = self.limit - self.total;
        let requested = remaining.min(buffer.len() as u64) as usize;
        let read = self
            .control
            .read(&mut self.inner, &mut buffer[..requested])?;
        self.total = self.total.saturating_add(read as u64);
        Ok(read)
    }
}

pub(super) fn archive_error(error: io::Error, context: &str) -> io::Error {
    match error.kind() {
        io::ErrorKind::Interrupted
        | io::ErrorKind::TimedOut
        | io::ErrorKind::WouldBlock
        | io::ErrorKind::OutOfMemory => error,
        _ => invalid_data(format!("{context}: {error}")),
    }
}

pub(super) fn strip_gzip_suffix(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".gzip") {
        name[..name.len() - 5].to_string()
    } else if lower.ends_with(".gz") {
        name[..name.len() - 3].to_string()
    } else {
        format!("{name}.decompressed")
    }
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
#[path = "../../tests/unit/filesystem/archive_helpers.rs"]
mod tests;
