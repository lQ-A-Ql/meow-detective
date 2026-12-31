use domain::structure::{RunKey, RunOwner, SourceRevisionRef};
use rusqlite::{params, OptionalExtension, Row};

use super::{
    StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo, StructureReceiptResult,
    StructureReceiptScope,
};

pub(super) const RECEIPT_COLUMNS: &str =
    "SELECT sequence,case_id,run_id,attempt_id,owner_id,source_id,source_revision,
        receipt_id,receipt_kind,receipt_json FROM structure_receipts";

pub(super) struct StoredRecord {
    pub sequence: u64,
    pub scope: StructureReceiptScope,
    pub receipt: StoredStructureReceipt,
    pub bytes: usize,
}

impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    /// Returns the immutable native body without choosing one of its run associations.
    /// Historical metadata does not grant a live read or publication authorization.
    pub fn get_native(
        &self,
        case_id: &str,
        receipt_id: &str,
    ) -> StructureReceiptResult<Option<StoredStructureReceipt>> {
        validate_lookup(case_id, receipt_id)?;
        self.find_body(case_id, receipt_id)
    }

    /// Historical metadata lookup; a stored receipt does not renew its live verification scope.
    pub fn get(
        &self,
        scope: &StructureReceiptScope,
        receipt_id: &str,
    ) -> StructureReceiptResult<Option<StoredStructureReceipt>> {
        scope.validate()?;
        validate_id(receipt_id)?;
        let stored = self.find_for_run(&scope.owner, receipt_id)?;
        Ok(stored
            .filter(|stored| stored.scope == *scope)
            .map(|stored| stored.receipt))
    }

    /// Resolves an attempt's recorded receipt without depending on a live source registration.
    pub fn get_for_run(
        &self,
        owner: &RunOwner,
        receipt_id: &str,
    ) -> StructureReceiptResult<Option<StoredStructureReceipt>> {
        owner
            .validate()
            .map_err(|_| StructureReceiptError::Binding)?;
        validate_id(receipt_id)?;
        Ok(self
            .find_for_run(owner, receipt_id)?
            .map(|stored| stored.receipt))
    }

    fn find_for_run(
        &self,
        owner: &RunOwner,
        receipt_id: &str,
    ) -> StructureReceiptResult<Option<StoredRecord>> {
        let stored = self
            .conn
            .prepare_cached(&format!(
                "{RECEIPT_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                    AND owner_id=?4 AND receipt_id=?5"
            ))?
            .query_row(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    receipt_id,
                ],
                raw_record,
            )
            .optional()?;
        stored.map(decode_record).transpose()
    }
}

pub(super) fn validate_lookup(case_id: &str, receipt_id: &str) -> StructureReceiptResult<()> {
    validate_label(case_id, "case id")?;
    validate_id(receipt_id)
}

fn validate_id(receipt_id: &str) -> StructureReceiptResult<()> {
    validate_label(receipt_id, "receipt id")
}

fn validate_label(value: &str, field: &'static str) -> StructureReceiptResult<()> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(StructureReceiptError::Invalid(field));
    }
    Ok(())
}

pub(super) struct RawRecord {
    sequence: u64,
    scope: StructureReceiptScope,
    id: String,
    kind: String,
    json: String,
}

pub(super) fn raw_record(row: &Row<'_>) -> rusqlite::Result<RawRecord> {
    let case_id: String = row.get(1)?;
    Ok(RawRecord {
        sequence: row.get(0)?,
        scope: StructureReceiptScope {
            owner: RunOwner {
                key: RunKey {
                    case_id: case_id.clone(),
                    run_id: row.get(2)?,
                },
                attempt_id: row.get(3)?,
                owner_id: row.get(4)?,
            },
            source_revision: SourceRevisionRef {
                case_id,
                source_id: row.get(5)?,
                revision: row.get(6)?,
            },
        },
        id: row.get(7)?,
        kind: row.get(8)?,
        json: row.get(9)?,
    })
}

pub(super) fn decode_record(raw: RawRecord) -> StructureReceiptResult<StoredRecord> {
    if raw.sequence == 0 {
        return Err(StructureReceiptError::Invalid("stored receipt bound"));
    }
    let receipt = StoredStructureReceipt::decode(&raw.json)?;
    raw.scope.require_receipt(&receipt)?;
    if receipt.id() != raw.id || receipt.kind() != raw.kind {
        return Err(StructureReceiptError::Binding);
    }
    Ok(StoredRecord {
        sequence: raw.sequence,
        scope: raw.scope,
        receipt,
        bytes: raw.json.len(),
    })
}
