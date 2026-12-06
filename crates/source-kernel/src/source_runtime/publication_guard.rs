use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::structure::SourceRevisionRef;

use super::{read_scope::SourceReadScope, SourceInvalidated};

#[derive(Clone)]
pub struct SourcePublicationGuard {
    scope: SourceReadScope,
    failed: Option<Arc<AtomicBool>>,
}

impl SourcePublicationGuard {
    pub fn window_identity(&self) -> (usize, Option<usize>) {
        (
            self.scope.identity(),
            self.failed
                .as_ref()
                .map(|failed| Arc::as_ptr(failed) as usize),
        )
    }

    pub(crate) fn verified(scope: SourceReadScope, failed: Arc<AtomicBool>) -> Self {
        Self {
            scope,
            failed: Some(failed),
        }
    }

    pub fn source(&self) -> &SourceRevisionRef {
        self.scope.source()
    }

    pub fn validate(&self) -> io::Result<()> {
        self.validate_window()?;
        self.scope.validate_full()
    }

    pub(crate) fn validate_epoch(&self) -> io::Result<()> {
        self.validate_window()?;
        self.scope.validate_epoch()
    }

    fn validate_window(&self) -> io::Result<()> {
        if self
            .failed
            .as_ref()
            .is_some_and(|failed| failed.load(Ordering::Acquire))
        {
            return Err(io::Error::other(SourceInvalidated));
        }
        Ok(())
    }
}

impl From<SourceReadScope> for SourcePublicationGuard {
    fn from(scope: SourceReadScope) -> Self {
        Self {
            scope,
            failed: None,
        }
    }
}
