use super::{formats::Backend, reopen::copy_backend, RawImageReader};
use crate::reader::ReaderInfo;
use std::{fs::File, io, path::PathBuf};

#[derive(Debug)]
pub struct RawImageOpenPlan {
    backend: Backend<()>,
    info: ReaderInfo,
    backing_paths: Vec<PathBuf>,
}

impl RawImageReader {
    pub fn into_open_plan(self) -> RawImageOpenPlan {
        RawImageOpenPlan {
            backend: copy_backend(&self.backend, &|_, _| Ok(()))
                .expect("discarding raw image handles cannot fail"),
            info: self.info,
            backing_paths: self.backing_paths,
        }
    }
}

impl RawImageOpenPlan {
    pub fn info(&self) -> &ReaderInfo {
        &self.info
    }

    pub fn backing_paths(&self) -> &[PathBuf] {
        &self.backing_paths
    }

    pub fn metadata_bytes(&self) -> u64 {
        super::resources::backend_bytes(&self.backend)
    }

    pub fn re_open(&self) -> io::Result<RawImageReader> {
        Ok(RawImageReader {
            backend: copy_backend(&self.backend, &|_, path| File::open(path))?,
            info: self.info.clone(),
            cursor: 0,
            metrics: Default::default(),
            backing_paths: self.backing_paths.clone(),
        })
    }
}
