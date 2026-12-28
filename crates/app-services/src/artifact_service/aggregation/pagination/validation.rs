use persistence_sqlite::CaseReadAccess;

use super::{
    invalid_cursor, storage_generation, ArtifactCursorContext, ArtifactPageCursor, ArtifactRepo,
    ArtifactServiceError, ArtifactSourcePage, ArtifactSourceState, CaseId, CURSOR_KIND,
    CURSOR_PAYLOAD_VERSION, MAX_CURSOR_SOURCES, MAX_CURSOR_VALUE_LENGTH,
};

pub(super) fn validate_artifact_revisions(
    case_conn: &(impl CaseReadAccess + ?Sized),
    connections: &mut crate::query_sources::QuerySources<'_>,
    sources: &[ArtifactSourcePage],
) -> Result<(), ArtifactServiceError> {
    for source in sources {
        let connection = connections.get(&source.state.source_id)?;
        let revision = ArtifactRepo::new(connection).cursor_revision()?;
        if revision != source.state.revision {
            return Err(invalid_cursor(format!(
                "artifact snapshot changed for source {}",
                source.state.source_id
            )));
        }
        source
            .identity
            .require_current(case_conn, &storage_generation(connection)?, revision)?;
    }
    Ok(())
}

pub(super) fn validate_artifact_snapshot(
    sources: &[ArtifactSourcePage],
) -> Result<(), ArtifactServiceError> {
    for source in sources {
        let visible = source
            .state
            .consumed
            .saturating_add(source.buffer.len() as u64);
        if visible > source.state.count || (source.exhausted && visible != source.state.count) {
            return Err(invalid_cursor(format!(
                "artifact snapshot changed for source {}",
                source.state.source_id
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_cursor_state(
    state: &ArtifactPageCursor,
    case_id: &CaseId,
    context: &ArtifactCursorContext,
) -> Result<(), ArtifactServiceError> {
    if state.version != CURSOR_PAYLOAD_VERSION
        || state.kind != CURSOR_KIND
        || state.case_id != case_id.0
        || &state.context != context
    {
        return Err(invalid_cursor("query context does not match"));
    }
    if state.sources.len() > MAX_CURSOR_SOURCES {
        return Err(invalid_cursor("source count exceeds the supported bound"));
    }
    let mut previous_source = None;
    let mut total = 0u64;
    for source in &state.sources {
        validate_source_state(source, previous_source)?;
        previous_source = Some(source.source_id.as_str());
        total = total.saturating_add(source.count);
    }
    if total != state.total {
        return Err(invalid_cursor("snapshot total is inconsistent"));
    }
    Ok(())
}

fn validate_source_state(
    source: &ArtifactSourceState,
    previous: Option<&str>,
) -> Result<(), ArtifactServiceError> {
    if source.source_id.is_empty()
        || source.source_id.len() > MAX_CURSOR_VALUE_LENGTH
        || source.consumed > source.count
        || previous.is_some_and(|previous| previous >= source.source_id.as_str())
        || (source.consumed == 0) != source.after.is_none()
    {
        return Err(invalid_cursor("source snapshot state is invalid"));
    }
    if source.after.as_ref().is_some_and(|after| {
        after.created_at.is_empty()
            || after.created_at.len() > MAX_CURSOR_VALUE_LENGTH
            || after.artifact_id.is_empty()
            || after.artifact_id.len() > MAX_CURSOR_VALUE_LENGTH
    }) {
        return Err(invalid_cursor("consumed sort key is invalid"));
    }
    Ok(())
}
