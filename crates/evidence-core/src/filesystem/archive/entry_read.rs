use super::*;

impl ArchiveFsReader {
    pub(super) fn open_entry(&self, entry: &ArchiveEntryMeta) -> io::Result<Box<dyn Read>> {
        self.control.check()?;
        if entry.is_dir {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "archive path is a directory",
            ));
        }
        if !entry.readable {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "symbolic and hard links are not followed",
            ));
        }
        match self.kind {
            ArchiveKind::Tar => {
                let mut file = File::open(&self.source_path)?;
                file.seek(SeekFrom::Start(entry.data_offset))?;
                Ok(Box::new(BoundedFileReader::new(
                    file,
                    entry.size,
                    self.control.clone(),
                )))
            }
            ArchiveKind::GzipTar => Ok(Box::new(GzipTarEntryReader::new(
                &self.source_path,
                entry.data_offset,
                entry.size,
                self.control.clone(),
            )?)),
            ArchiveKind::GzipSingle => Ok(Box::new(GzipSingleEntryReader::new(
                &self.source_path,
                entry.size,
                self.control.clone(),
            )?)),
        }
    }
}
