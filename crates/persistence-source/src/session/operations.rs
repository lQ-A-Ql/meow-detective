use super::SourceWriteSession;
use persistence_sqlite::{DbError, DbResult};

impl SourceWriteSession {
    /// Keep source validity checks installed through every owner transaction commit.
    /// A predicate returning true rejects the commit.
    pub fn with_commit_fence<T, E>(
        &mut self,
        abort: impl FnMut() -> bool + Send + 'static,
        operation: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        if self.in_transaction() {
            return Err(DbError::System(
                "source commit fence requires an owner transaction boundary".into(),
            )
            .into());
        }
        let outer = self.fences.is_none();
        let state = self
            .fences
            .clone()
            .unwrap_or_else(persistence_sqlite::FenceState::for_source);
        let token = state.push(abort)?;
        if outer {
            let hook_state = state.clone();
            self.fences = Some(state.clone());
            if let Err(error) = self.conn.commit_hook(Some(move || hook_state.evaluate())) {
                if let Err(cleanup) = state.pop(token) {
                    tracing::error!(error = %cleanup, "source commit fence registration scope cleanup failed");
                }
                if let Err(cleanup) = self.clear_commit_fence() {
                    tracing::error!(error = %cleanup, "source commit fence registration hook cleanup failed");
                }
                return Err(DbError::from(error).into());
            }
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(self)));
        let transaction_left_open = self.in_transaction();
        if transaction_left_open {
            if let Err(error) = self.conn.execute_batch("ROLLBACK") {
                tracing::error!(error = %error, "source fenced operation left a transaction open and rollback failed");
            }
        }
        let scope = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.pop(token)));
        let cleanup = if outer {
            self.clear_commit_fence()
        } else {
            Ok(())
        };
        match result {
            Err(payload) => {
                if let Ok(Err(error)) = scope {
                    tracing::error!(error = %error, "source commit fence panic scope cleanup failed");
                }
                if let Err(error) = cleanup {
                    tracing::error!(error = %error, "source commit fence panic hook cleanup failed");
                }
                std::panic::resume_unwind(payload)
            }
            Ok(result) => {
                let rejected = match scope {
                    Ok(scope) => scope?,
                    Err(payload) => {
                        if let Err(error) = cleanup {
                            tracing::error!(error = %error, "source commit fence capture-drop panic hook cleanup failed");
                        }
                        std::panic::resume_unwind(payload)
                    }
                };
                cleanup?;
                if transaction_left_open {
                    return Err(DbError::System(
                        "source fenced operation left a transaction open".into(),
                    )
                    .into());
                }
                match result {
                    Err(error) => Err(error),
                    Ok(_) if rejected => Err(DbError::SourceRevisionChanged.into()),
                    Ok(value) => Ok(value),
                }
            }
        }
    }

    fn clear_commit_fence(&mut self) -> DbResult<()> {
        let cleanup = self.conn.commit_hook(None::<fn() -> bool>);
        match cleanup {
            Ok(()) => {
                self.fences = None;
                Ok(())
            }
            Err(error) => {
                if self.in_transaction() {
                    if let Err(rollback) = self.conn.execute_batch("ROLLBACK") {
                        tracing::error!(error = %rollback, "failed source fence rollback failed");
                    }
                }
                if let Err(retirement) = self.conn.execute_batch("PRAGMA query_only=ON") {
                    tracing::error!(error = %retirement, "failed source fence read-only retirement failed");
                }
                Err(error.into())
            }
        }
    }
}
