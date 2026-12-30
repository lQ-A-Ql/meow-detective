use crate::{DbError, DbResult};
use rusqlite::Connection;

pub(super) struct StorageRebuild<'a> {
    conn: &'a Connection,
    enabled: bool,
    rename_policy: Option<bool>,
}

impl<'a> StorageRebuild<'a> {
    pub(super) fn is_rebuild(name: &str) -> bool {
        matches!(
            name,
            "0072_storage_object_versions"
                | "0073_structure_core_s01"
                | "0089_structure_run_request_capacity"
                | "0108_retire_provenance_assertions"
                | "0110_storage_publications"
        )
    }

    pub(super) fn prepare(conn: &'a Connection, name: &str) -> DbResult<Self> {
        let enabled = Self::is_rebuild(name);
        let rename_policy = if matches!(
            name,
            "0089_structure_run_request_capacity" | "0110_storage_publications"
        ) {
            Some(conn.query_row("PRAGMA legacy_alter_table", [], |row| row.get(0))?)
        } else {
            None
        };
        if enabled && !conn.is_autocommit() {
            return Err(DbError::Migration(
                "storage rebuild requires an independent migration transaction".into(),
            ));
        }
        let rebuild = Self {
            conn,
            enabled,
            rename_policy,
        };
        if enabled {
            conn.execute_batch("PRAGMA foreign_keys=OFF")?;
            if rename_policy.is_some() {
                conn.execute_batch("PRAGMA legacy_alter_table=ON")?;
            }
        }
        Ok(rebuild)
    }

    pub(super) fn validate(&self) -> DbResult<()> {
        if self.enabled {
            let invalid: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
                [],
                |row| row.get(0),
            )?;
            if invalid {
                return Err(DbError::Migration(
                    "rebuilt database references are invalid".into(),
                ));
            }
        }
        Ok(())
    }
}

impl Drop for StorageRebuild<'_> {
    fn drop(&mut self) {
        if self.enabled {
            if !self.conn.is_autocommit() {
                self.conn
                    .execute_batch("ROLLBACK")
                    .expect("release failed storage rebuild transaction");
            }
            self.conn
                .execute_batch("PRAGMA foreign_keys=ON")
                .expect("restore migration foreign keys");
            if let Some(policy) = self.rename_policy {
                self.conn
                    .pragma_update(None, "legacy_alter_table", policy)
                    .expect("restore migration rename policy");
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/storage_versions_migration.rs"]
mod tests;
