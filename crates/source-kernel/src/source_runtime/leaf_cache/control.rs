use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{flight::check_active, flight::Flight, LeafCacheError};

/// Cooperative cancellation checked by the calling loader between bounded I/O units.
/// This value and its borrowed consumer flag never enter the cache or returned buffer.
pub struct LeafLoadControl<'a> {
    flight: &'a Flight,
    owner_cancel: &'a AtomicBool,
    owner_deadline: Option<u64>,
}

impl<'a> LeafLoadControl<'a> {
    pub(super) fn new(
        flight: &'a Flight,
        owner_cancel: &'a AtomicBool,
        owner_deadline: Option<u64>,
    ) -> Self {
        Self {
            flight,
            owner_cancel,
            owner_deadline,
        }
    }

    pub fn check_active(&self) -> Result<(), LeafCacheError> {
        self.flight.require_valid()?;
        if self.flight.shared_cancel.load(Ordering::Acquire) {
            return Err(LeafCacheError::AllConsumersCancelled);
        }
        match check_active(self.owner_cancel, self.owner_deadline) {
            Ok(()) => Ok(()),
            Err(LeafCacheError::Cancelled | LeafCacheError::DeadlineExceeded) => {
                self.flight.cancel_if_no_consumers()
            }
            Err(error) => Err(error),
        }
    }

    pub fn check_io(&self) -> io::Result<()> {
        self.check_active()
            .map_err(|error| io::Error::new(io::ErrorKind::Interrupted, error))
    }

    /// Call `check_io` again between reads; the flag alone cannot observe owner changes.
    pub fn cancel_flag(&self) -> io::Result<&AtomicBool> {
        self.check_io()?;
        Ok(&self.flight.shared_cancel)
    }
}
