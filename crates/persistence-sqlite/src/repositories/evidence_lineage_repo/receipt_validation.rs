use domain::evidence_lineage::{ReceiptKind, ReceiptRef};
use rusqlite::{params, Connection, OptionalExtension};

use crate::repositories::structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo};
use crate::repositories::{
    catalog_publication_repo::CatalogPublicationRepo, source_revision_repo::SourceRevisionRepo,
};

use super::{reference_validation, LineageRepoError, LineageRepoResult};

pub(super) fn resolve(conn: &Connection, receipt: &ReceiptRef) -> LineageRepoResult<()> {
    reference_validation::require_current(conn, receipt.generation().source_revision())?;
    match receipt.kind() {
        ReceiptKind::ReadVerification | ReceiptKind::SnapshotAnalysis => structure(conn, receipt),
        ReceiptKind::ObservationPublication => observation(conn, receipt),
        ReceiptKind::SourcePublication => source_publication(conn, receipt),
    }
}

fn structure(conn: &Connection, reference: &ReceiptRef) -> LineageRepoResult<()> {
    let receipt = StructureReceiptRepo::<crate::ReadOnly>::from_conn(conn)
        .get_native(reference.generation().case_id(), reference.id())?
        .ok_or(LineageRepoError::NotFound("native receipt"))?;
    require_structure_reference(reference, &receipt)?;
    if SourceRevisionRepo::<crate::ReadOnly>::from_conn(conn)
        .dependency_revisions(receipt.source_revision())?
        != receipt.dependency_revisions()
    {
        return Err(LineageRepoError::Binding("receipt dependency closure"));
    }
    Ok(())
}

pub(super) fn require_structure_reference(
    reference: &ReceiptRef,
    receipt: &StoredStructureReceipt,
) -> LineageRepoResult<()> {
    let (kind, generation) = match receipt {
        StoredStructureReceipt::Range(value) => {
            (ReceiptKind::ReadVerification, &value.generation_identity)
        }
        StoredStructureReceipt::Snapshot(value) => {
            (ReceiptKind::SnapshotAnalysis, &value.generation_identity)
        }
    };
    if kind != reference.kind()
        || receipt.id() != reference.id()
        || receipt.source_revision() != reference.generation().source_revision()
        || generation != reference.generation().generation()
    {
        return Err(LineageRepoError::Binding("receipt generation"));
    }
    Ok(())
}

fn observation(conn: &Connection, reference: &ReceiptRef) -> LineageRepoResult<()> {
    let source = reference.generation().source_revision();
    let published: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM structure_observations
         WHERE case_id=?1 AND source_id=?2 AND source_revision=?3
            AND generation=?4 AND receipt=?5 AND state='published')",
        params![
            source.case_id,
            source.source_id,
            source.revision,
            reference.generation().generation(),
            reference.id(),
        ],
        |row| row.get(0),
    )?;
    if !published {
        return Err(LineageRepoError::Binding("published observation receipt"));
    }
    Ok(())
}

fn source_publication(conn: &Connection, reference: &ReceiptRef) -> LineageRepoResult<()> {
    let source = reference.generation().source_revision();
    let fingerprint: Option<String> = conn
        .query_row(
            "SELECT attempt.input_fingerprint
             FROM structure_view_attempts AS attempt
             JOIN data_source_catalog_publications AS publication
                ON publication.data_source_id=attempt.derived_source_id
                AND publication.attempt_id=attempt.attempt_id
                AND publication.input_fingerprint=attempt.input_fingerprint
             WHERE attempt.derived_source_id=?1 AND attempt.generation=?2 AND attempt.receipt=?3
                AND publication.catalog_digest=?3 AND publication.state='published'",
            params![
                source.source_id,
                reference.generation().generation(),
                reference.id()
            ],
            |row| row.get(0),
        )
        .optional()?;
    let fingerprint =
        fingerprint.ok_or(LineageRepoError::NotFound("source generation publication"))?;
    let publications = CatalogPublicationRepo::<crate::ReadOnly>::from_conn(conn);
    let source_id = domain::DataSourceId(source.source_id.clone());
    let publication = publications
        .find(&source_id)?
        .ok_or(LineageRepoError::NotFound("source catalog publication"))?;
    let published = publications.is_published(
        &source_id,
        &fingerprint,
        &publication.source_db_rel_path,
        reference.id(),
    )?;
    if !published {
        return Err(LineageRepoError::Binding("source publication visibility"));
    }
    Ok(())
}
