use super::{unique_suffix, ArtifactStorageError, ArtifactStore, ObjectAddress, StoredObject};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

pub struct ArtifactWriter<'a> {
    store: &'a ArtifactStore,
    file: Option<File>,
    path: PathBuf,
    digest: Sha256,
    length: u64,
}

impl ArtifactStore {
    pub fn writer(&self) -> Result<ArtifactWriter<'_>, ArtifactStorageError> {
        let directory = self.objects_root.join(".staging");
        fs::create_dir_all(&directory)?;
        let path = directory.join(format!("{}.{}.tmp", std::process::id(), unique_suffix()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(ArtifactWriter {
            store: self,
            file: Some(file),
            path,
            digest: Sha256::new(),
            length: 0,
        })
    }
}

impl ArtifactWriter<'_> {
    pub fn finish(mut self) -> Result<StoredObject, ArtifactStorageError> {
        let file = self.file.take().expect("artifact writer is open");
        file.sync_all()?;
        drop(file);
        let address =
            ObjectAddress::from_digest(std::mem::take(&mut self.digest).finalize().into());
        let destination = self.store.object_path(&address);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        let stored =
            self.store
                .publish_temporary(&self.path, &destination, &address, self.length)?;
        Ok(stored)
    }
}

impl Write for ArtifactWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self
            .file
            .as_mut()
            .expect("artifact writer is open")
            .write(bytes)?;
        self.digest.update(&bytes[..written]);
        self.length += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().expect("artifact writer is open").flush()
    }
}

impl Drop for ArtifactWriter<'_> {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}
