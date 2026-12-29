use std::{cmp::Ordering, collections::VecDeque, path::Path};

use domain::{artifact_query::ArtifactRow, CaseId, DataSourceId, QueryPage};
use infrastructure::paging::{decode_opaque_cursor, encode_opaque_cursor, validate_page_offset};
use persistence_source::repositories::ArtifactCursorRow;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::ArtifactSortKey;
use persistence_sqlite::CaseReadAccess;
use serde::{Deserialize, Serialize};

use super::super::{source_routing::artifact_to_source_row, ArtifactServiceError};
use crate::query_sources::QuerySources;
use crate::result_query::{
    generation_digest, native_from_connection, storage_generation, ResultReadIdentity,
};
use domain::evidence_lineage::EvidenceRef;

mod offset;
mod validation;
use validation::{validate_artifact_revisions, validate_artifact_snapshot, validate_cursor_state};

const CURSOR_PAYLOAD_VERSION: u8 = 4;
const CURSOR_KIND: &str = "artifact";
const MAX_CURSOR_SOURCES: usize = 256;
const MAX_CURSOR_VALUE_LENGTH: usize = 4_096;
const MAX_SOURCE_LOOKAHEAD: usize = 32;
const MAX_PAGE_LOOKAHEAD: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArtifactCursorContext {
    family: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArtifactConsumedKey {
    created_at: String,
    artifact_id: String,
}

impl From<&ArtifactSortKey> for ArtifactConsumedKey {
    fn from(key: &ArtifactSortKey) -> Self {
        Self {
            created_at: key.created_at.clone(),
            artifact_id: key.artifact_id.clone(),
        }
    }
}

impl ArtifactConsumedKey {
    fn to_repo_key(&self) -> ArtifactSortKey {
        ArtifactSortKey {
            created_at: self.created_at.clone(),
            artifact_id: self.artifact_id.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArtifactSourceState {
    source_id: String,
    revision: u64,
    count: u64,
    consumed: u64,
    after: Option<ArtifactConsumedKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArtifactPageCursor {
    version: u8,
    kind: String,
    case_id: String,
    context: ArtifactCursorContext,
    total: u64,
    sources: Vec<ArtifactSourceState>,
    generation_digest: String,
}

struct ArtifactSourcePage {
    state: ArtifactSourceState,
    buffer: VecDeque<ArtifactCursorRow>,
    exhausted: bool,
    identity: ResultReadIdentity,
}

impl ArtifactSourcePage {
    fn ensure_head(
        &mut self,
        connections: &mut QuerySources<'_>,
        family: Option<&str>,
        batch_size: u32,
    ) -> Result<(), ArtifactServiceError> {
        if self.exhausted || !self.buffer.is_empty() {
            return Ok(());
        }
        let after = self
            .state
            .after
            .as_ref()
            .map(ArtifactConsumedKey::to_repo_key);
        let connection = connections.get(&self.state.source_id)?;
        if connection.generation_name()? != self.identity.origin.storage_generation {
            return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
        }
        let rows = ArtifactRepo::new(connection).list_by_family_after(
            family,
            after.as_ref(),
            batch_size,
        )?;
        self.exhausted = rows.len() < batch_size as usize;
        self.buffer.extend(rows);
        Ok(())
    }

    fn consume_head(&mut self) -> Result<ArtifactCursorRow, ArtifactServiceError> {
        let row = self.buffer.pop_front().ok_or_else(|| {
            ArtifactServiceError::other("artifact cursor selected a source without a head row")
        })?;
        self.state.after = Some(ArtifactConsumedKey::from(&row.sort_key));
        self.state.consumed = self.state.consumed.saturating_add(1);
        Ok(row)
    }
}

#[cfg(feature = "test-fixtures")]
pub fn get_artifact_rows_page_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    family: Option<&str>,
    offset: u64,
    limit: u32,
) -> Result<QueryPage<ArtifactRow>, ArtifactServiceError> {
    get_artifact_rows_page_with_cursor_for_case(
        case_conn, case_root, case_id, family, offset, limit, None,
    )
}

pub fn get_artifact_rows_page_with_cursor_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    family: Option<&str>,
    offset: u64,
    limit: u32,
    cursor: Option<&str>,
) -> Result<QueryPage<ArtifactRow>, ArtifactServiceError> {
    validate_page_offset(offset)
        .map_err(|error| ArtifactServiceError::invalid_input(error.to_string()))?;
    if cursor.is_some() && offset != 0 {
        return Err(ArtifactServiceError::invalid_input(
            "offset must be zero when cursor is provided",
        ));
    }
    if cursor.is_some() || offset == 0 {
        return query_cursor_page(case_conn, case_root, case_id, family, limit, cursor);
    }
    offset::query_page(case_conn, case_root, case_id, family, offset, limit)
}

fn query_cursor_page(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    family: Option<&str>,
    limit: u32,
    cursor: Option<&str>,
) -> Result<QueryPage<ArtifactRow>, ArtifactServiceError> {
    let context = ArtifactCursorContext {
        family: family.map(str::to_owned),
    };
    let mut connections = QuerySources::new(case_conn, case_root, case_id)?;
    let (state, sources) = match cursor {
        Some(cursor) => resume_cursor(case_conn, &mut connections, case_id, cursor, &context)?,
        None => capture_cursor(case_conn, &mut connections, case_id, context)?,
    };
    paginate_cursor(case_conn, &mut connections, state, sources, limit)
}

fn capture_cursor(
    case_conn: &(impl CaseReadAccess + ?Sized),
    connections: &mut QuerySources<'_>,
    case_id: &CaseId,
    context: ArtifactCursorContext,
) -> Result<(ArtifactPageCursor, Vec<ArtifactSourcePage>), ArtifactServiceError> {
    let ids = connections.ids();
    let mut total = 0u64;
    let mut sources = Vec::with_capacity(ids.len());
    for source_id in ids {
        let connection = connections.get(&source_id.0)?;
        let repo = ArtifactRepo::new(connection);
        let revision = repo.cursor_revision()?;
        let identity = ResultReadIdentity::capture(
            case_conn,
            case_id,
            &source_id,
            native_from_connection(connection)?,
            revision,
            "artifacts",
        )?;
        let count = repo.count_for_family(context.family.as_deref())?;
        total = total.saturating_add(count);
        sources.push(new_source_page(source_id, revision, count, identity));
    }
    let state = ArtifactPageCursor {
        version: CURSOR_PAYLOAD_VERSION,
        kind: CURSOR_KIND.to_string(),
        case_id: case_id.0.clone(),
        context,
        total,
        sources: sources.iter().map(|source| source.state.clone()).collect(),
        generation_digest: generation_digest(sources.iter().map(|source| &source.identity))?,
    };
    Ok((state, sources))
}

fn resume_cursor(
    case_conn: &(impl CaseReadAccess + ?Sized),
    connections: &mut QuerySources<'_>,
    case_id: &CaseId,
    encoded: &str,
    context: &ArtifactCursorContext,
) -> Result<(ArtifactPageCursor, Vec<ArtifactSourcePage>), ArtifactServiceError> {
    let state: ArtifactPageCursor =
        decode_opaque_cursor(encoded).map_err(|error| invalid_cursor(error.to_string()))?;
    validate_cursor_state(&state, case_id, context)?;
    let ids = connections.ids();
    if ids
        .iter()
        .map(|id| &id.0)
        .ne(state.sources.iter().map(|s| &s.source_id))
    {
        return Err(invalid_cursor("data source set changed"));
    }
    let mut sources = Vec::with_capacity(ids.len());
    for (source_id, source_state) in ids.into_iter().zip(state.sources.iter().cloned()) {
        let connection = connections.get(&source_id.0)?;
        let repo = ArtifactRepo::new(connection);
        if repo.cursor_revision()? != source_state.revision {
            return Err(invalid_cursor(format!(
                "artifact snapshot changed for source {}",
                source_id.0
            )));
        }
        let identity = ResultReadIdentity::capture(
            case_conn,
            case_id,
            &source_id,
            native_from_connection(connection)?,
            source_state.revision,
            "artifacts",
        )?;
        let current_count = repo.count_for_family(context.family.as_deref())?;
        if current_count != source_state.count {
            return Err(invalid_cursor(format!(
                "artifact snapshot changed for source {}",
                source_id.0
            )));
        }
        sources.push(ArtifactSourcePage {
            exhausted: source_state.consumed >= source_state.count,
            state: source_state,
            buffer: VecDeque::new(),
            identity: identity.into_reopenable(),
        });
    }
    if generation_digest(sources.iter().map(|source| &source.identity))? != state.generation_digest
    {
        return Err(invalid_cursor("artifact source generation changed"));
    }
    Ok((state, sources))
}

fn paginate_cursor(
    case_conn: &(impl CaseReadAccess + ?Sized),
    connections: &mut QuerySources<'_>,
    mut state: ArtifactPageCursor,
    mut sources: Vec<ArtifactSourcePage>,
    limit: u32,
) -> Result<QueryPage<ArtifactRow>, ArtifactServiceError> {
    let batch_size = cursor_batch_size(limit, sources.len());
    let mut items = Vec::with_capacity(limit as usize);
    connections.require_current()?;
    while items.len() < limit as usize {
        fill_artifact_heads(
            connections,
            &mut sources,
            state.context.family.as_deref(),
            batch_size,
        )?;
        validate_artifact_snapshot(&sources)?;
        let Some(source_index) = next_artifact_source(&sources) else {
            break;
        };
        let row = sources[source_index].consume_head()?;
        let mut item = artifact_to_source_row(
            &row.artifact,
            &DataSourceId(sources[source_index].state.source_id.clone()),
        );
        let identity = &sources[source_index].identity;
        item.evidence_ref = Some(
            EvidenceRef::artifact(identity.generation.clone(), row.artifact.id)
                .map_err(|error| ArtifactServiceError::other(error.to_string()))?,
        );
        item.origin = Some(identity.origin.clone());
        item.source_ref = row
            .artifact
            .source_object_id
            .as_ref()
            .map(|source| identity.file_reference(&source.0))
            .transpose()?;
        items.push(item);
    }
    fill_artifact_heads(
        connections,
        &mut sources,
        state.context.family.as_deref(),
        batch_size,
    )?;
    validate_artifact_snapshot(&sources)?;
    validate_artifact_revisions(case_conn, connections, &sources)?;
    connections.require_current()?;
    let has_more = sources.iter().any(|source| !source.buffer.is_empty());
    state.sources = sources.into_iter().map(|source| source.state).collect();
    let next_cursor = has_more
        .then(|| encode_opaque_cursor(&state))
        .transpose()
        .map_err(|error| ArtifactServiceError::other(error.to_string()))?;
    Ok(QueryPage {
        total: state.total,
        items,
        next_cursor,
    })
}

fn fill_artifact_heads(
    connections: &mut QuerySources<'_>,
    sources: &mut [ArtifactSourcePage],
    family: Option<&str>,
    batch_size: u32,
) -> Result<(), ArtifactServiceError> {
    for source in sources {
        source.ensure_head(connections, family, batch_size)?;
    }
    Ok(())
}

fn next_artifact_source(sources: &[ArtifactSourcePage]) -> Option<usize> {
    sources
        .iter()
        .enumerate()
        .filter_map(|(index, source)| source.buffer.front().map(|head| (index, source, head)))
        .min_by(|(_, left_source, left), (_, right_source, right)| {
            compare_artifact_rows(left_source, left, right_source, right)
        })
        .map(|(index, _, _)| index)
}

fn compare_artifact_rows(
    left_source: &ArtifactSourcePage,
    left: &ArtifactCursorRow,
    right_source: &ArtifactSourcePage,
    right: &ArtifactCursorRow,
) -> Ordering {
    right
        .sort_key
        .created_at
        .cmp(&left.sort_key.created_at)
        .then_with(|| {
            left_source
                .state
                .source_id
                .cmp(&right_source.state.source_id)
        })
        .then_with(|| left.sort_key.artifact_id.cmp(&right.sort_key.artifact_id))
}

fn new_source_page(
    source_id: DataSourceId,
    revision: u64,
    count: u64,
    identity: ResultReadIdentity,
) -> ArtifactSourcePage {
    ArtifactSourcePage {
        state: ArtifactSourceState {
            source_id: source_id.0,
            revision,
            count,
            consumed: 0,
            after: None,
        },
        buffer: VecDeque::new(),
        exhausted: count == 0,
        identity: identity.into_reopenable(),
    }
}

fn cursor_batch_size(limit: u32, source_count: usize) -> u32 {
    if source_count == 0 {
        return 1;
    }
    let budget = (limit as usize).clamp(1, MAX_PAGE_LOOKAHEAD);
    budget.div_ceil(source_count).clamp(1, MAX_SOURCE_LOOKAHEAD) as u32
}

fn invalid_cursor(reason: impl AsRef<str>) -> ArtifactServiceError {
    ArtifactServiceError::invalid_input(format!(
        "invalid or stale artifact cursor: {}",
        reason.as_ref()
    ))
}
