use domain::{EntryStatus, EvidenceCitation, NotebookEntry, NotebookEntryType};

use super::InvestigationStep;

pub(super) fn entry_type_str(entry_type: &NotebookEntryType) -> &'static str {
    match entry_type {
        NotebookEntryType::Observation => "observation",
        NotebookEntryType::Hypothesis => "hypothesis",
        NotebookEntryType::Finding => "finding",
        NotebookEntryType::ActionItem => "action_item",
        NotebookEntryType::Conclusion => "conclusion",
    }
}

pub(super) fn entry_status_str(status: &EntryStatus) -> &'static str {
    match status {
        EntryStatus::Draft => "draft",
        EntryStatus::Reviewed => "reviewed",
        EntryStatus::Final => "final",
    }
}

pub(super) fn row_to_notebook_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<NotebookEntry> {
    let tags_str: String = row.get(7)?;
    let tags: Vec<String> = serde_json::from_str(&tags_str).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(NotebookEntry {
        id: row.get(0)?,
        case_id: row.get(1)?,
        parent_id: row.get(2)?,
        author: row.get(3)?,
        entry_type: parse_entry_type(&row.get::<_, String>(4)?, 4)?,
        title: row.get(5)?,
        body_markdown: row.get(6)?,
        tags,
        status: parse_entry_status(&row.get::<_, String>(8)?, 8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

pub(super) fn row_to_citation(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvidenceCitation> {
    let target_json: String = row.get(3)?;
    let target: domain::notebook::CitationTarget =
        serde_json::from_str(&target_json).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, error.into())
        })?;
    let expected_kind = match &target {
        domain::notebook::CitationTarget::Evidence(_) => "evidence",
        domain::notebook::CitationTarget::Entity(_) => "entity",
        domain::notebook::CitationTarget::Lead(_) => "lead",
        domain::notebook::CitationTarget::NotebookEntry(_) => "notebook_entry",
    };
    if row.get::<_, String>(2)? != expected_kind {
        return Err(invalid_text(
            2,
            "citation target kind does not match its reference",
        ));
    }
    Ok(EvidenceCitation {
        id: row.get(0)?,
        entry_id: row.get(1)?,
        target,
        display_label: row.get(4)?,
        snippet: row.get(5)?,
        cited_at: row.get(6)?,
    })
}

pub(super) fn row_to_step(row: &rusqlite::Row<'_>) -> rusqlite::Result<InvestigationStep> {
    Ok(InvestigationStep {
        id: row.get(0)?,
        case_id: row.get(1)?,
        step_kind: row.get(2)?,
        params_json: row.get(3)?,
        timestamp: row.get(4)?,
        duration_ms: row.get(5)?,
        case_state_hash: row.get(6)?,
        success: row.get::<_, Option<i32>>(7)?.map(|value| value != 0),
        error_code: row.get(8)?,
    })
}

fn parse_entry_type(value: &str, column: usize) -> rusqlite::Result<NotebookEntryType> {
    Ok(match value {
        "observation" => NotebookEntryType::Observation,
        "hypothesis" => NotebookEntryType::Hypothesis,
        "finding" => NotebookEntryType::Finding,
        "action_item" => NotebookEntryType::ActionItem,
        "conclusion" => NotebookEntryType::Conclusion,
        _ => return Err(invalid_text(column, "unknown notebook entry type")),
    })
}

fn parse_entry_status(value: &str, column: usize) -> rusqlite::Result<EntryStatus> {
    Ok(match value {
        "draft" => EntryStatus::Draft,
        "reviewed" => EntryStatus::Reviewed,
        "final" => EntryStatus::Final,
        _ => return Err(invalid_text(column, "unknown notebook entry status")),
    })
}

fn invalid_text(column: usize, message: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        std::io::Error::new(std::io::ErrorKind::InvalidData, message).into(),
    )
}
