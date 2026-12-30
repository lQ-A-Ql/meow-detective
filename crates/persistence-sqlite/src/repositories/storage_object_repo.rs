use crate::connection::{DbError, DbResult};
use rusqlite::{params, Connection, OptionalExtension};
mod inventory;
mod inventory_query;
mod lvm;
mod versions;

pub use lvm::LvmMember;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StorageObjectRecord {
    pub id: String,
    pub case_id: String,
    pub object_kind: String,
    pub name: String,
    pub identity_state: String,
    pub status: String,
    pub provenance_json: String,
}

pub struct StorageObjectRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StorageObjectRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn insert_if_absent(&self, record: &StorageObjectRecord) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT OR IGNORE INTO storage_objects (id, case_id, object_kind, name, identity_state, status, provenance_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![record.id, record.case_id, record.object_kind, record.name, record.identity_state, record.status, record.provenance_json],
        )?;
        Ok(())
    }

    pub fn find(&self, object_id: &str) -> DbResult<Option<StorageObjectRecord>> {
        self.conn.query_row(
            "SELECT id, case_id, object_kind, name, identity_state, status, provenance_json FROM storage_objects WHERE id = ?1",
            [object_id],
            |row| Ok(StorageObjectRecord { id: row.get(0)?, case_id: row.get(1)?, object_kind: row.get(2)?, name: row.get(3)?, identity_state: row.get(4)?, status: row.get(5)?, provenance_json: row.get(6)? }),
        ).optional().map_err(Into::into)
    }

    pub fn insert_relation(
        &self,
        source_object_id: &str,
        target_object_id: &str,
        relation_kind: &str,
        confidence: &str,
        provenance_json: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let same_case: bool = self.conn.query_row(
            "SELECT COUNT(*) = 1 FROM storage_objects AS source JOIN storage_objects AS target ON target.id = ?2 WHERE source.id = ?1 AND source.case_id = target.case_id",
            params![source_object_id, target_object_id], |row| row.get(0),
        )?;
        if !same_case {
            return Err(DbError::System(
                "storage relation objects must share a case".to_string(),
            ));
        }
        self.conn.execute(
            "INSERT INTO storage_relations (source_object_id, target_object_id, relation_kind, confidence, provenance_json) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![source_object_id, target_object_id, relation_kind, confidence, provenance_json],
        )?;
        Ok(())
    }
}
