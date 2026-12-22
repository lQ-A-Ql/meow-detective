use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
};

use source_kernel::{
    resources::{current_pool, ResourceError, ResourcePermit, Resources},
    source_runtime::held_file_observation,
};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

use super::{validate_member, SourceSnapshot};

pub(crate) struct ReadWindow {
    files: Vec<File>,
    _permit: ResourcePermit,
}

impl ReadWindow {
    pub(crate) fn open(snapshot: &SourceSnapshot) -> io::Result<Self> {
        let handles = snapshot.0.len() as u64;
        let permit = current_pool()
            .try_acquire(Resources {
                handles,
                bytes: handles * 4096,
                ..Default::default()
            })
            .map_err(ResourceError::into_io)?;
        let files = snapshot
            .0
            .iter()
            .map(|member| {
                let file = OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ)
                    .open(&member.0)?;
                validate_member(member, held_file_observation(&file)?)?;
                Ok(file)
            })
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            files,
            _permit: permit,
        })
    }

    pub(crate) fn validate(&self, snapshot: &SourceSnapshot) -> io::Result<()> {
        for (file, member) in self.files.iter().zip(&snapshot.0) {
            validate_member(member, held_file_observation(file)?)?;
        }
        Ok(())
    }
}
