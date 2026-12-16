use super::*;

impl CaseReadView<'_> {
    pub fn with_read_snapshot<T, E>(
        &self,
        operation: impl FnOnce(&CaseReadSnapshot<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Deferred)
            .map_err(DbError::from)?;
        let snapshot = CaseReadSnapshot { tx };
        let value = operation(&snapshot)?;
        snapshot.tx.finish().map_err(DbError::from)?;
        Ok(value)
    }
}

impl fmt::Debug for CaseReadView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaseReadView").finish_non_exhaustive()
    }
}

impl CaseWriteSession {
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
                "case commit fence requires an owner transaction boundary".into(),
            )
            .into());
        }
        let outer = self.fences.is_none();
        let state = self.fences.clone().unwrap_or_default();
        let token = state.push(abort)?;
        if outer {
            let hook_state = state.clone();
            self.fences = Some(state.clone());
            if let Err(error) = self.conn.commit_hook(Some(move || hook_state.evaluate())) {
                if let Err(cleanup) = state.pop(token) {
                    tracing::error!(error = %cleanup, "case commit fence registration scope cleanup failed");
                }
                if let Err(cleanup) = self.clear_commit_fence() {
                    tracing::error!(error = %cleanup, "case commit fence registration hook cleanup failed");
                }
                return Err(DbError::from(error).into());
            }
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(self)));
        let transaction_left_open = self.in_transaction();
        if transaction_left_open {
            if let Err(error) = self.conn.execute_batch("ROLLBACK") {
                tracing::error!(error = %error, "case fenced operation left a transaction open and rollback failed");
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
                    tracing::error!(error = %error, "case commit fence panic scope cleanup failed");
                }
                if let Err(error) = cleanup {
                    tracing::error!(error = %error, "case commit fence panic hook cleanup failed");
                }
                std::panic::resume_unwind(payload)
            }
            Ok(result) => {
                let rejected = match scope {
                    Ok(scope) => scope?,
                    Err(payload) => {
                        if let Err(error) = cleanup {
                            tracing::error!(error = %error, "case commit fence capture-drop panic hook cleanup failed");
                        }
                        std::panic::resume_unwind(payload)
                    }
                };
                cleanup?;
                if transaction_left_open {
                    return Err(DbError::System(
                        "case fenced operation left a transaction open".into(),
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
                        tracing::error!(error = %rollback, "failed case fence rollback failed");
                    }
                }
                if let Err(retirement) = self.conn.execute_batch("PRAGMA query_only=ON") {
                    tracing::error!(error = %retirement, "failed case fence read-only retirement failed");
                }
                Err(error.into())
            }
        }
    }

    pub fn set_busy_timeout(&self, timeout: std::time::Duration) -> DbResult<()> {
        self.conn.busy_timeout(timeout)?;
        Ok(())
    }

    pub fn checkpoint(&self) -> DbResult<()> {
        self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        Ok(())
    }
}
