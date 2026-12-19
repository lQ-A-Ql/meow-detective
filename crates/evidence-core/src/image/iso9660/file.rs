use super::{Arc, EvidenceReader, Mutex};
use std::io::{self, Read, Seek, SeekFrom};

pub(super) struct IsoFileReader {
    pub(super) reader: Arc<Mutex<Box<dyn EvidenceReader>>>,
    pub(super) offset: u64,
    pub(super) length: u64,
    pub(super) position: u64,
}

impl Read for IsoFileReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.length || buffer.is_empty() {
            return Ok(0);
        }
        let amount = (self.length - self.position).min(buffer.len() as u64) as usize;
        let mut reader = self
            .reader
            .lock()
            .map_err(|_| io::Error::other("ISO9660 reader lock is poisoned"))?;
        reader.seek(SeekFrom::Start(self.offset + self.position))?;
        let read = reader.read(&mut buffer[..amount])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "ISO9660 file extent ended before its declared length",
            ));
        }
        self.position = self.position.saturating_add(read as u64);
        Ok(read)
    }
}

impl Seek for IsoFileReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let next = match position {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::Current(offset) => i128::from(self.position) + i128::from(offset),
            SeekFrom::End(offset) => i128::from(self.length) + i128::from(offset),
        };
        if next < 0 || next > i128::from(u64::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek position is outside the ISO9660 file",
            ));
        }
        self.position = next as u64;
        Ok(self.position)
    }
}
