use super::intent::PendingIntent;
use crate::runtime::SourceStoreCloseGuard;
use persistence_sqlite::DbResult;
use std::path::PathBuf;

pub(super) struct QuarantinedGeneration {
    intent: PendingIntent,
    quarantine: PathBuf,
    _close: SourceStoreCloseGuard,
}

impl QuarantinedGeneration {
    pub(super) fn new(
        intent: PendingIntent,
        quarantine: PathBuf,
        close: SourceStoreCloseGuard,
    ) -> Self {
        Self {
            intent,
            quarantine,
            _close: close,
        }
    }

    pub(super) fn remove(self) -> DbResult<()> {
        std::fs::remove_dir_all(&self.quarantine)?;
        super::intent::finish(self.intent)
    }

    #[cfg(test)]
    pub(super) fn intent(&self) -> &PendingIntent {
        &self.intent
    }
}
