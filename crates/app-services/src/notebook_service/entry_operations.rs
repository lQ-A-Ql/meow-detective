use domain::NotebookEntry;
use persistence_sqlite::repositories::notebook_repo::{NotebookEntryFilters, NotebookRepo};
use persistence_sqlite::{CaseReadAccess, CaseReadSession, CaseWriteAccess};
use uuid::Uuid;

use super::{paging, NotebookError, NotebookPage};

/// Create a new notebook entry.
#[allow(clippy::too_many_arguments)]
pub fn create_entry(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    author: &str,
    entry_type: &domain::NotebookEntryType,
    title: &str,
    body_markdown: &str,
    tags: &[String],
    status: &domain::EntryStatus,
    parent_id: Option<&str>,
) -> Result<NotebookEntry, NotebookError> {
    if let Some(parent_id) = parent_id {
        require_entry(conn, case_id, parent_id)?;
    }
    let now = chrono::Utc::now().to_rfc3339();
    let id = Uuid::new_v4().to_string();

    let entry = NotebookEntry {
        id,
        case_id: case_id.to_string(),
        parent_id: parent_id.map(str::to_string),
        author: author.to_string(),
        entry_type: *entry_type,
        title: title.to_string(),
        body_markdown: body_markdown.to_string(),
        tags: tags.to_vec(),
        status: *status,
        created_at: now.clone(),
        updated_at: now,
    };

    let repo = NotebookRepo::new(conn);
    repo.create_entry(&entry)?;

    Ok(entry)
}

/// Update an existing notebook entry.
///
/// Only the provided fields are updated; others are left unchanged.
pub fn update_entry(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    entry_id: &str,
    title: Option<&str>,
    body_markdown: Option<&str>,
    tags: Option<&[String]>,
    status: Option<&domain::EntryStatus>,
) -> Result<NotebookEntry, NotebookError> {
    require_entry(conn, case_id, entry_id)?;
    let now = chrono::Utc::now().to_rfc3339();
    let repo = NotebookRepo::new(conn);
    let domain_status = status.copied();

    repo.update_entry(
        entry_id,
        title,
        body_markdown,
        tags,
        domain_status.as_ref(),
        &now,
    )?;

    let updated = repo
        .get_entry(entry_id)?
        .ok_or_else(|| NotebookError::NotFound(format!("entry not found: {entry_id}")))?;

    Ok(updated)
}

/// List notebook entries for a case, with optional filters.
pub fn list_entries(
    conn: &mut CaseReadSession,
    case_id: &str,
    filters: &NotebookEntryFilters,
    cursor: Option<&str>,
) -> Result<NotebookPage<NotebookEntry>, NotebookError> {
    let limit = paging::limit(filters.limit)?;
    conn.with_read_snapshot(|transaction| {
        let repo = NotebookRepo::new(&transaction);
        let state = paging::begin(
            repo.entries_revision(case_id)?,
            case_id,
            paging::Collection::Entries,
            &(
                &filters.entry_type,
                &filters.status,
                &filters.tags,
                &filters.search,
                limit,
            ),
            cursor,
        )?;
        let mut bounded = filters.clone();
        bounded.limit = Some(limit + 1);
        bounded.after = state.after().cloned();
        let entries = repo.list_entries(case_id, &bounded)?;
        state.finish(entries, limit, |entry| {
            persistence_sqlite::repositories::notebook_repo::NotebookPageKey {
                timestamp: entry.created_at.clone(),
                id: entry.id.clone(),
            }
        })
    })
}

/// Read a bounded conversation page in parent-before-child order.
pub fn get_thread(
    conn: &mut CaseReadSession,
    case_id: &str,
    entry_id: &str,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> Result<NotebookPage<NotebookEntry>, NotebookError> {
    let limit = paging::limit(limit)?;
    conn.with_read_snapshot(|transaction| {
        require_entry(&transaction, case_id, entry_id)?;
        let repository = NotebookRepo::new(&transaction);
        let state = paging::begin(
            repository.entries_revision(case_id)?,
            case_id,
            paging::Collection::Thread,
            &(entry_id, limit),
            cursor,
        )?;
        let entries = repository.get_thread_page(case_id, entry_id, state.after(), limit + 1)?;
        let page = state.finish(entries, limit, |(entry, depth)| {
            persistence_sqlite::repositories::notebook_repo::NotebookThreadKey {
                depth: *depth,
                timestamp: entry.created_at.clone(),
                id: entry.id.clone(),
            }
        })?;
        Ok(NotebookPage {
            items: page.items.into_iter().map(|(entry, _)| entry).collect(),
            next_cursor: page.next_cursor,
        })
    })
}

pub(super) fn require_entry(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    entry_id: &str,
) -> Result<NotebookEntry, NotebookError> {
    let entry = NotebookRepo::new(conn)
        .get_entry(entry_id)?
        .ok_or_else(|| NotebookError::NotFound("notebook entry".into()))?;
    if entry.case_id != case_id {
        return Err(NotebookError::WrongCase);
    }
    Ok(entry)
}
