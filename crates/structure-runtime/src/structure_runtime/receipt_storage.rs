use domain::structure::RunOwner;
use persistence_sqlite::repositories::structure_receipt_repo::{
    StoredStructureReceipt, StructureReceiptRepo, StructureReceiptScope,
};

use super::{ActivityProof, RuntimeError};

pub(super) fn persist(
    transaction: &rusqlite::Transaction<'_>,
    owner: &RunOwner,
    proof: &ActivityProof,
) -> Result<(), RuntimeError> {
    let receipt = match proof {
        ActivityProof::Range(proof) => StoredStructureReceipt::Range(proof.receipt().clone()),
        ActivityProof::Snapshot(proof) => StoredStructureReceipt::Snapshot(proof.receipt().clone()),
    };
    StructureReceiptRepo::new(transaction).insert_in_transaction(
        &StructureReceiptScope {
            owner: owner.clone(),
            source_revision: proof.source_revision().clone(),
        },
        &receipt,
    )?;
    Ok(())
}
