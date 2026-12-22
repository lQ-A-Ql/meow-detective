use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::reader::{ReaderAllocationScope, ReaderResourceHold};
use source_kernel::{
    resources::current_pool,
    source_runtime::{HeldPhysicalFile, WorkspaceAdmission},
};

use super::{validate_member, SourceSnapshot};

pub(crate) struct ReadWindow {
    files: Vec<HeldPhysicalFile>,
    _permit: Arc<dyn ReaderResourceHold>,
}

impl ReadWindow {
    pub(crate) fn buffer_bytes(snapshot: &SourceSnapshot) -> u64 {
        snapshot.0.len() as u64 * 4096
    }

    pub(crate) fn combined_handles(member_handles: u64) -> io::Result<u64> {
        member_handles.checked_mul(2).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "physical reader handle count overflows",
            )
        })
    }

    pub(crate) fn require_capacity(
        snapshot: &SourceSnapshot,
        scope: Option<&dyn ReaderAllocationScope>,
    ) -> io::Result<()> {
        let handles = Self::combined_handles(snapshot.0.len() as u64)?;
        match scope {
            Some(scope) => scope.require_reader_capacity(1, handles),
            None => WorkspaceAdmission(current_pool()).require_reader_capacity(1, handles),
        }
    }

    pub(crate) fn open(
        snapshot: &SourceSnapshot,
        cancel: &AtomicBool,
        scope: Option<&dyn ReaderAllocationScope>,
    ) -> io::Result<Self> {
        evidence_core::reader::check_read_control(cancel, None)?;
        let handles = snapshot.0.len() as u64;
        let bytes = Self::buffer_bytes(snapshot);
        let permit = match scope {
            Some(scope) => scope.acquire_window(bytes, handles),
            None => WorkspaceAdmission(current_pool()).acquire_window(bytes, handles),
        }?;
        let files = snapshot
            .0
            .iter()
            .map(|member| {
                evidence_core::reader::check_read_control(cancel, None)?;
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

#[cfg(test)]
#[path = "../../../tests/unit/physical_read_window.rs"]
mod tests;
