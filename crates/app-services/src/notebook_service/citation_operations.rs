use domain::notebook::CitationTarget;
use domain::EvidenceCitation;
use persistence_sqlite::repositories::notebook_repo::NotebookRepo;
use rusqlite::Connection;
use uuid::Uuid;

use super::NotebookError;

/// Add an evidence citation linking a notebook entry to a graph node.
pub fn add_citation(
    conn: &Connection,
    case_root: &std::path::Path,
    case_id: &str,
    entry_id: &str,
    target: CitationTarget,
    display_label: &str,
    snippet: Option<&str>,
) -> Result<EvidenceCitation, NotebookError> {
    let transaction = conn.unchecked_transaction()?;
    super::entry_operations::require_entry(&transaction, case_id, entry_id)?;
    super::citation_targets::validate(&transaction, case_root, case_id, &target)?;
    let citation = EvidenceCitation {
        id: Uuid::new_v4().to_string(),
        entry_id: entry_id.to_string(),
        target,
        display_label: display_label.to_string(),
        snippet: snippet.map(str::to_string),
        cited_at: chrono::Utc::now().to_rfc3339(),
    };

    NotebookRepo::new(&transaction).add_citation(&citation)?;
    transaction.commit()?;

    Ok(citation)
}
