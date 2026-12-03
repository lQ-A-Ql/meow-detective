use std::{
    io::{self, Read},
    sync::{atomic::AtomicBool, Arc},
};

#[derive(Clone, Default)]
pub(crate) struct ReadControl {
    cancel: Arc<AtomicBool>,
    deadline_unix_ms: Option<u64>,
}

impl ReadControl {
    pub(crate) fn new(cancel: Arc<AtomicBool>, deadline_unix_ms: Option<u64>) -> Self {
        Self {
            cancel,
            deadline_unix_ms,
        }
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        crate::reader::check_read_control(&self.cancel, self.deadline_unix_ms)
    }

    pub(crate) fn read(
        &self,
        reader: &mut (impl Read + ?Sized),
        buffer: &mut [u8],
    ) -> io::Result<usize> {
        self.check()?;
        let requested = buffer.len().min(32 * 1024);
        let result = reader.read(&mut buffer[..requested]);
        if let Err(error) = self.check() {
            if let Ok(length) = result {
                buffer[..length].fill(0);
            }
            return Err(error);
        }
        result
    }
}
