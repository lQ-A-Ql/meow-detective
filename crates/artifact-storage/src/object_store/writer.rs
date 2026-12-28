use super::{ArtifactStorageError, ArtifactStore, ObjectAddress, StoredObject};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

pub struct ArtifactWriter<'a> {
    store: &'a ArtifactStore,
    file: tempfile::NamedTempFile,
    digest: Sha256,
    length: u64,
}

impl ArtifactStore {
    pub fn writer(&self) -> Result<ArtifactWriter<'_>, ArtifactStorageError> {
        Ok(ArtifactWriter {
            store: self,
            file: self.stage()?,
            digest: Sha256::new(),
            length: 0,
        })
    }
}

impl ArtifactWriter<'_> {
    pub fn finish(self) -> Result<StoredObject, ArtifactStorageError> {
        let address = ObjectAddress::from_digest(self.digest.finalize().into());
        self.store
            .publish_temporary(self.file, &address, self.length)
    }
}

impl Write for ArtifactWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.digest.update(&bytes[..written]);
        self.length += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
