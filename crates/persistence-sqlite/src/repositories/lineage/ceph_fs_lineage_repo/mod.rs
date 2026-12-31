mod digest;
mod query;
mod records;
mod validation;
mod write;

use rusqlite::Connection;

use crate::connection::DbResult;

pub use digest::cephfs_lineage_fingerprint;
pub use records::{
    CephFsDerivedLineageAggregate, CephFsDerivedLineageRecord, CephFsDerivedMapProvenanceRecord,
    CephFsDerivedPoolRecord, CephFsDerivedPoolSourceRecord,
};

pub struct CephFsDerivedLineageRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> CephFsDerivedLineageRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn insert(&self, aggregate: &CephFsDerivedLineageAggregate) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        validation::validate_aggregate(aggregate)?;
        let transaction = crate::atomic::AtomicWrite::new(self.conn)?;
        validation::validate_ownership(&transaction, aggregate)?;
        write::insert(&transaction, aggregate)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn find_by_data_source(
        &self,
        data_source_id: &str,
    ) -> DbResult<Option<CephFsDerivedLineageAggregate>> {
        let aggregate = query::find(self.conn, data_source_id)?;
        if let Some(aggregate) = &aggregate {
            validation::validate_aggregate(aggregate)?;
        }
        Ok(aggregate)
    }
}

pub fn insert_cephfs_lineage_in_transaction(
    tx: &crate::CaseWriteTx<'_>,
    aggregate: &CephFsDerivedLineageAggregate,
) -> DbResult<()> {
    let conn = crate::session::write_conn(tx);
    validation::validate_aggregate(aggregate)?;
    validation::validate_ownership(conn, aggregate)?;
    write::insert(conn, aggregate)
}
