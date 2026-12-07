use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef},
    notebook::CitationTarget,
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use rusqlite::Connection;
use std::path::Path;

use super::NotebookError;

pub(super) fn validate(
    connection: &Connection,
    root: &Path,
    case_id: &str,
    target: &CitationTarget,
) -> Result<(), NotebookError> {
    match target {
        CitationTarget::Evidence(reference) => evidence(connection, root, case_id, reference),
        CitationTarget::NotebookEntry(id) => {
            super::entry_operations::require_entry(connection, case_id, id)?;
            Ok(())
        }
        CitationTarget::Entity(id) | CitationTarget::Lead(id) => {
            if id.trim().is_empty() {
                return Err(NotebookError::Invalid("citation target is required"));
            }
            let node = crate::graph_service::get_graph_node_for_case_read_only(
                connection, root, case_id, id,
            )?;
            let exists = node.as_ref().is_some_and(|node| {
                node.id == *id
                    && node.case_id == case_id
                    && matches!(
                        (target, &node.node_type),
                        (
                            CitationTarget::Entity(_),
                            domain::NodeType::Entity
                        ) | (
                            CitationTarget::Lead(_),
                            domain::NodeType::Lead
                        )
                    )
            });
            if !exists {
                return Err(NotebookError::NotFound("citation target".into()));
            }
            Ok(())
        }
    }
}

fn evidence(
    connection: &Connection,
    root: &Path,
    case_id: &str,
    reference: &EvidenceRef,
) -> Result<(), NotebookError> {
    reference
        .validate()
        .map_err(|error| NotebookError::Other(error.to_string()))?;
    if reference.case_id() != case_id {
        return Err(NotebookError::WrongCase);
    }
    let source = reference
        .source()
        .ok_or(NotebookError::Invalid("citation source is required"))?;
    SourceRevisionRepo::new(connection).require_current(source)?;
    let local = reference
        .local_id()
        .ok_or(NotebookError::Invalid("citation object is required"))?;
    let id = source_kernel::source_db::encode_source_scoped_id(
        &domain::DataSourceId(source.source_id.clone()),
        local,
    );
    let case = domain::CaseId(case_id.into());
    let actual = match reference.kind() {
        EvidenceKind::File => Some(
            evidence_access::file_service::get_file_metadata_for_case(
                connection, root, &case, &id,
            )?
            .evidence_ref,
        ),
        EvidenceKind::Artifact => crate::artifact_service::get_artifact_row_by_id_for_case(
            connection, root, &case, reference,
        )?
        .and_then(|row| row.evidence_ref),
        EvidenceKind::Timeline => crate::timeline_service::get_timeline_event_by_id_for_case(
            connection, root, &case, reference,
        )?
        .and_then(|row| row.evidence_ref),
        _ => {
            return Err(NotebookError::Invalid(
                "citation evidence kind is unsupported",
            ))
        }
    };
    if actual.as_ref() != Some(reference) {
        return Err(NotebookError::EvidenceChanged);
    }
    SourceRevisionRepo::new(connection).require_current(source)?;
    Ok(())
}
