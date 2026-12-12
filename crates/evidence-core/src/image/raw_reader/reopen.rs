use super::{formats::Backend, RawImageReader};
use std::{fs::File, io, path::Path};

impl RawImageReader {
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            backend: copy_backend(&self.backend, &|file, _| file.try_clone())?,
            info: self.info.clone(),
            cursor: self.cursor,
            metrics: Default::default(),
            backing_paths: self.backing_paths.clone(),
        })
    }

    /// Reuses parsed mappings with independent file handles. The owner validates the evidence snapshot.
    pub fn re_open(&self) -> io::Result<Self> {
        Ok(Self {
            backend: reopen_backend(&self.backend)?,
            info: self.info.clone(),
            cursor: 0,
            metrics: Default::default(),
            backing_paths: self.backing_paths.clone(),
        })
    }
}

fn reopen_backend(backend: &Backend) -> io::Result<Backend> {
    copy_backend(backend, &|_, path| File::open(path))
}

pub(super) fn copy_backend<From, To>(
    backend: &Backend<From>,
    open: &impl Fn(&From, &Path) -> io::Result<To>,
) -> io::Result<Backend<To>> {
    Ok(match backend {
        Backend::Flat {
            file,
            path,
            base_offset,
        } => Backend::Flat {
            file: open(file, path)?,
            path: path.clone(),
            base_offset: *base_offset,
        },
        Backend::DynamicVhd {
            file,
            path,
            table_offset,
            block_size,
            bat,
            parent,
        } => Backend::DynamicVhd {
            file: open(file, path)?,
            path: path.clone(),
            table_offset: *table_offset,
            block_size: *block_size,
            bat: bat.clone(),
            parent: parent
                .as_deref()
                .map(|parent| copy_backend(parent, open))
                .transpose()?
                .map(Box::new),
        },
        Backend::Qcow2 {
            file,
            path,
            cluster_bits,
            virtual_size,
            l1,
            parent,
        } => Backend::Qcow2 {
            file: open(file, path)?,
            path: path.clone(),
            cluster_bits: *cluster_bits,
            virtual_size: *virtual_size,
            l1: l1.clone(),
            parent: parent
                .as_deref()
                .map(|parent| copy_backend(parent, open))
                .transpose()?
                .map(Box::new),
        },
        Backend::Vhdx {
            file,
            path,
            block_size,
            chunk_ratio,
            virtual_size,
            bat,
            parent,
        } => Backend::Vhdx {
            file: open(file, path)?,
            path: path.clone(),
            block_size: *block_size,
            chunk_ratio: *chunk_ratio,
            virtual_size: *virtual_size,
            bat: bat.clone(),
            parent: parent
                .as_deref()
                .map(|parent| copy_backend(parent, open))
                .transpose()?
                .map(Box::new),
        },
    })
}
