use sha2::{Digest, Sha256};
use std::io::{self, Write};

pub(super) struct DigestWriter<W> {
    output: W,
    digest: Sha256,
    bytes: u64,
}

impl<W: Write> DigestWriter<W> {
    pub(super) fn new(output: W) -> Self {
        Self {
            output,
            digest: Sha256::new(),
            bytes: 0,
        }
    }

    pub(super) fn finish(self) -> (u64, String) {
        (self.bytes, hex::encode(self.digest.finalize()))
    }
}

impl<W: Write> Write for DigestWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.output.write(bytes)?;
        self.digest.update(&bytes[..written]);
        self.bytes += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/report/digest_writer.rs"]
mod tests;
