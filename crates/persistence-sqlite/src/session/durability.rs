use super::{CaseWriteSession, DbError};

impl CaseWriteSession {
    /// Scope FULL durability to the transaction which publishes a sealed archive.
    pub fn with_durable_publication<T, E>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let prior: i64 = self
            .conn
            .pragma_query_value(None, "synchronous", |row| row.get(0))
            .map_err(DbError::from)?;
        if prior >= 2 {
            return operation(self);
        }
        self.conn
            .pragma_update(None, "synchronous", 2)
            .map_err(DbError::from)?;
        let result = operation(self);
        self.conn
            .pragma_update(None, "synchronous", prior)
            .map_err(DbError::from)?;
        result
    }
}
