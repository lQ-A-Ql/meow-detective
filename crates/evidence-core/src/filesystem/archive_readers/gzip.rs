use flate2::read::MultiGzDecoder;
use std::fs::File;
use std::io::{self, Read, SeekFrom};
use std::path::{Path, PathBuf};

use crate::filesystem::{archive_readers::BoundedFileReader, read_control::ReadControl};

pub(crate) fn skip_exact(
    reader: &mut dyn Read,
    mut amount: u64,
    control: &ReadControl,
) -> io::Result<()> {
    let mut buffer = [0u8; 32 * 1024];
    while amount > 0 {
        let requested = amount.min(buffer.len() as u64) as usize;
        let read = control.read(reader, &mut buffer[..requested])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "archive entry ended before requested offset",
            ));
        }
        amount -= read as u64;
    }
    Ok(())
}

pub(crate) struct GzipTarEntryReader {
    source_path: PathBuf,
    tar_offset: u64,
    position: u64,
    length: u64,
    decoder: MultiGzDecoder<BoundedFileReader>,
    control: ReadControl,
}

impl GzipTarEntryReader {
    pub(crate) fn new(
        path: &Path,
        tar_offset: u64,
        length: u64,
        control: ReadControl,
    ) -> io::Result<Self> {
        let decoder = open_decoder(path, &control)?;
        let mut reader = Self {
            source_path: path.to_path_buf(),
            tar_offset,
            position: 0,
            length,
            decoder,
            control,
        };
        skip_exact(&mut reader.decoder, tar_offset, &reader.control)?;
        Ok(reader)
    }

    fn reset_and_skip(&mut self, position: u64) -> io::Result<()> {
        self.decoder = open_decoder(&self.source_path, &self.control)?;
        skip_exact(
            &mut self.decoder,
            self.tar_offset.saturating_add(position),
            &self.control,
        )?;
        self.position = position;
        Ok(())
    }
}

impl Read for GzipTarEntryReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let remaining = self.length.saturating_sub(self.position);
        if remaining == 0 || buffer.is_empty() {
            self.control.check()?;
            return Ok(0);
        }
        let requested = remaining.min(buffer.len() as u64) as usize;
        let read = self
            .control
            .read(&mut self.decoder, &mut buffer[..requested])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "gzip tar entry ended before its declared size",
            ));
        }
        self.position = self.position.saturating_add(read as u64);
        Ok(read)
    }
}

impl std::io::Seek for GzipTarEntryReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.control.check()?;
        let next = bounded_seek(position, self.position, self.length)?;
        self.reset_and_skip(next)?;
        Ok(next)
    }
}

pub(crate) struct GzipSingleEntryReader {
    source_path: PathBuf,
    position: u64,
    length: u64,
    decoder: MultiGzDecoder<BoundedFileReader>,
    control: ReadControl,
}

impl GzipSingleEntryReader {
    pub(crate) fn new(path: &Path, length: u64, control: ReadControl) -> io::Result<Self> {
        let decoder = open_decoder(path, &control)?;
        Ok(Self {
            source_path: path.to_path_buf(),
            position: 0,
            length,
            decoder,
            control,
        })
    }

    fn reset_and_skip(&mut self, position: u64) -> io::Result<()> {
        self.decoder = open_decoder(&self.source_path, &self.control)?;
        skip_exact(&mut self.decoder, position, &self.control)?;
        self.position = position;
        Ok(())
    }
}

impl Read for GzipSingleEntryReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let remaining = self.length.saturating_sub(self.position);
        if buffer.is_empty() {
            self.control.check()?;
            return Ok(0);
        }
        if remaining == 0 {
            let mut probe = [0u8; 1];
            return match self.control.read(&mut self.decoder, &mut probe)? {
                0 => Ok(0),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "gzip payload exceeds its declared size",
                )),
            };
        }
        let requested = remaining.min(buffer.len() as u64) as usize;
        let read = self
            .control
            .read(&mut self.decoder, &mut buffer[..requested])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "gzip payload ended before its declared size",
            ));
        }
        self.position = self.position.saturating_add(read as u64);
        Ok(read)
    }
}

impl std::io::Seek for GzipSingleEntryReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.control.check()?;
        let next = bounded_seek(position, self.position, self.length)?;
        self.reset_and_skip(next)?;
        Ok(next)
    }
}

fn open_decoder(
    path: &Path,
    control: &ReadControl,
) -> io::Result<MultiGzDecoder<BoundedFileReader>> {
    control.check()?;
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    Ok(MultiGzDecoder::new(BoundedFileReader::new(
        file,
        length,
        control.clone(),
    )))
}

fn bounded_seek(position: SeekFrom, current: u64, length: u64) -> io::Result<u64> {
    let next = match position {
        SeekFrom::Start(value) => value as i128,
        SeekFrom::Current(value) => current as i128 + value as i128,
        SeekFrom::End(value) => length as i128 + value as i128,
    };
    if !(0..=length as i128).contains(&next) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "archive seek is outside the entry",
        ));
    }
    Ok(next as u64)
}
