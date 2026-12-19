use std::{collections::HashSet, hash::Hash, io, mem::size_of};

/// Separate retained catalog results from working buffers local to the parser.
pub struct CatalogMemory<'a> {
    retain: &'a mut dyn FnMut(usize) -> io::Result<()>,
    scratch: &'a mut dyn FnMut(usize) -> io::Result<Option<CatalogMemoryHold>>,
}

pub type CatalogMemoryHold = Box<dyn Send + Sync>;

/// Keep a completed working buffer admitted until its bytes are dropped.
pub struct CatalogBuffer<T> {
    data: Vec<T>,
    _reservation: CatalogScratch,
}

impl<T> CatalogBuffer<T> {
    pub fn new(data: Vec<T>, reservation: CatalogScratch) -> Self {
        Self {
            data,
            _reservation: reservation,
        }
    }
}

impl<T> std::ops::Deref for CatalogBuffer<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.data
    }
}

/// A replacement allocation may overlap its predecessor during growth.
/// Declare a charge before the buffer it accounts for so the buffer drops first.
#[derive(Default)]
pub struct CatalogScratch {
    hold: Option<CatalogMemoryHold>,
}

impl CatalogScratch {
    pub fn reserve_vec<T>(
        &mut self,
        memory: &mut CatalogMemory<'_>,
        data: &mut Vec<T>,
        additional: usize,
    ) -> io::Result<()> {
        let needed = data
            .len()
            .checked_add(additional)
            .ok_or_else(capacity_overflow)?;
        if needed <= data.capacity() {
            return Ok(());
        }
        let capacity = needed.max(data.capacity().saturating_mul(2));
        let bytes = capacity
            .checked_mul(size_of::<T>())
            .ok_or_else(capacity_overflow)?;
        let replacement = memory.scratch(bytes)?;
        data.try_reserve_exact(capacity - data.len())
            .map_err(io::Error::other)?;
        self.hold = replacement;
        Ok(())
    }

    pub fn reserve_set<T: Eq + Hash>(
        &mut self,
        memory: &mut CatalogMemory<'_>,
        set: &mut HashSet<T>,
    ) -> io::Result<()> {
        if set.len() < set.capacity() {
            return Ok(());
        }
        let additional = set.len().max(4);
        let needed = set
            .len()
            .checked_add(additional)
            .ok_or_else(capacity_overflow)?;
        // Allow for power-of-two buckets, a control byte per slot, and slack.
        let bytes = needed
            .checked_mul(3 * (size_of::<T>() + 1))
            .ok_or_else(capacity_overflow)?;
        let replacement = memory.scratch(bytes)?;
        set.try_reserve(additional).map_err(io::Error::other)?;
        self.hold = replacement;
        Ok(())
    }
}

fn capacity_overflow() -> io::Error {
    io::Error::new(
        io::ErrorKind::OutOfMemory,
        "catalog scratch capacity overflows",
    )
}

impl<'a> CatalogMemory<'a> {
    pub fn new(
        retain: &'a mut dyn FnMut(usize) -> io::Result<()>,
        scratch: &'a mut dyn FnMut(usize) -> io::Result<Option<CatalogMemoryHold>>,
    ) -> Self {
        Self { retain, scratch }
    }

    pub fn retain(&mut self, bytes: usize) -> io::Result<()> {
        (self.retain)(bytes)
    }

    pub fn scratch(&mut self, bytes: usize) -> io::Result<Option<CatalogMemoryHold>> {
        (self.scratch)(bytes)
    }
}
