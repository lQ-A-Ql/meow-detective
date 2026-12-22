use std::io;

use source_kernel::{
    resources::{current_pool, ResourceError, ResourcePermit, Resources},
    source_runtime::HeldPhysicalFile,
};

use super::{validate_member, SourceSnapshot};

pub(crate) struct ReadWindow {
    files: Vec<HeldPhysicalFile>,
    _permit: ResourcePermit,
}

impl ReadWindow {
    pub(crate) fn open(snapshot: &SourceSnapshot) -> io::Result<Self> {
        let handles = snapshot.0.len() as u64;
        let permit = current_pool()
            .try_acquire(
                Resources {
                    handles,
                    bytes: handles * 4096,
                    ..Default::default()
                },
                None,
            )
            .map_err(ResourceError::into_io)?;
        let files = snapshot
            .0
            .iter()
            .map(|member| {
                let file = HeldPhysicalFile::open(&member.0)?;
                validate_member(member, file.observe()?)?;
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
            validate_member(member, file.observe()?)?;
        }
        Ok(())
    }
}
