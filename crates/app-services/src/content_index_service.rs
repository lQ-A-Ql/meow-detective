pub mod coverage;
mod manifest;
mod projection;
mod workspace;
use domain::{CaseId, DataSourceId};
use persistence_source::repositories::{content_index_repo::ContentIndexRepo, file_repo::FileRepo};
use search::SearchIndex;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use transport::{
    dto::{ContentIndexSummaryDto, EvidenceTaskRequestDto},
    CommandError,
};

pub fn build(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source_id: &str,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<ContentIndexSummaryDto, CommandError> {
    ensure_active(cancel)?;
    let request = EvidenceTaskRequestDto::ContentIndex {
        data_source_id: source_id.into(),
    };
    let revision = crate::evidence_tasks::revision(connection, root, case, &request)?;
    let source_id = DataSourceId(source_id.into());
    let source = source_kernel::source_db::open_ready_source_read_only_by_id(
        connection, root, case, &source_id,
    )
    .map_err(CommandError::from_service_error)?;
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
            .current(&case.0, &source_id.0)
            .map_err(CommandError::from_service_error)?
            .0;
    let scope =
        source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(root, &reference)
            .map_err(CommandError::from_service_error)?;
    let current =
        source_kernel::source_db::registered_source_index_dir(connection, root, &source_id)
            .map_err(CommandError::from_service_error)?;
    let expected = FileRepo::new(&source.connection)
        .count_by_data_source(&source_id)
        .map_err(CommandError::from_service_error)?;
    let key = manifest::fingerprint(&source_id.0, &revision);
    let next = current.with_extension(format!("content-{}", &key[..32]));
    let repository = ContentIndexRepo::new(connection);
    let publication = Publication {
        connection,
        root,
        case,
        source: &source_id,
        scope: &scope,
        revision: &revision,
        search_revision: import_core::search_metadata_projection::input_revision(
            &source.connection,
        )
        .map_err(CommandError::from_service_error)?,
        current: &current,
        key: &key,
    };
    let prepared = workspace::prepare(
        &repository,
        &source_id,
        &revision,
        &current,
        &next,
        expected,
    )?;
    build_prepared(
        prepared,
        &source.connection,
        &publication,
        &next,
        cancel,
        progress,
    )
}

fn build_prepared(
    prepared: workspace::Prepared,
    source: &rusqlite::Connection,
    publication: &Publication<'_>,
    next: &Path,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<ContentIndexSummaryDto, CommandError> {
    if let workspace::Prepared::Published { index, summary } = prepared {
        publication.finish(&index)?;
        return Ok(summary);
    }
    let workspace::Prepared::Build {
        index,
        mut summary,
        mut after,
        build_id,
    } = prepared
    else {
        unreachable!()
    };
    let projection = crate::search_metadata_projection::MetadataProjection::new(
        publication.scope,
        publication.search_revision.clone(),
    )
    .map_err(CommandError::from_service_error)?;
    let opstamp = index_source(
        source,
        publication,
        &index,
        IndexPageContext {
            source_id: &publication.source.0,
            projection: &projection,
            repository: ContentIndexRepo::new(publication.connection),
            key: publication.key,
            cancel,
            progress,
        },
        &mut summary,
        &mut after,
    )?;
    ensure_active(cancel)?;
    projection.validate(
        publication.source,
        &crate::search_metadata_projection::input_revision(source)
            .map_err(CommandError::from_service_error)?,
    )?;
    publication
        .scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    let summary = seal_build(
        &ContentIndexRepo::new(publication.connection),
        publication.key,
        next,
        &index,
        manifest::Manifest {
            source_revision: publication.revision.into(),
            summary,
            index_generation: index.generation().into(),
            build_id,
            index_opstamp: opstamp,
        },
    )?;
    drop(index);
    publication.replace(next)?;
    Ok(summary)
}

struct Publication<'a> {
    connection: &'a rusqlite::Connection,
    root: &'a Path,
    case: &'a CaseId,
    source: &'a DataSourceId,
    scope: &'a source_kernel::source_runtime::read_scope::SourceReadScope,
    revision: &'a str,
    search_revision: String,
    current: &'a Path,
    key: &'a str,
}

impl Publication<'_> {
    fn replace(&self, next: &Path) -> Result<(), CommandError> {
        crate::search_service::clear_source_file_search_cache(self.root, &self.source.0)
            .map_err(CommandError::from_service_error)?;
        crate::import_analysis::replace_index_generation(next, self.current)
            .map_err(CommandError::from_service_error)?;
        let index = SearchIndex::open(self.current).map_err(index_error)?;
        self.finish(&index)
    }

    fn finish(&self, index: &SearchIndex) -> Result<(), CommandError> {
        let request = EvidenceTaskRequestDto::ContentIndex {
            data_source_id: self.source.0.clone(),
        };
        if crate::evidence_tasks::revision(self.connection, self.root, self.case, &request)?
            != self.revision
        {
            return Err(CommandError::security(
                "Content index input changed before publication",
            ));
        }
        let control = source_kernel::source_db::open_registered_source_db_read_only(
            self.connection,
            self.root,
            self.source,
        )
        .map_err(CommandError::from_service_error)?;
        import_core::search_metadata_projection::publish_generation(
            &control,
            self.scope,
            self.current,
            &self.search_revision,
            index.generation(),
            index.schema_version(),
        )
        .map_err(CommandError::from_service_error)?;
        ContentIndexRepo::new(self.connection)
            .publish(self.key)
            .map_err(CommandError::from_service_error)
    }
}

fn seal_build(
    repository: &ContentIndexRepo<'_>,
    key: &str,
    next: &Path,
    index: &SearchIndex,
    mut marker: manifest::Manifest,
) -> Result<ContentIndexSummaryDto, CommandError> {
    if projection::processed(&marker.summary) != marker.summary.expected
        || index.document_count().map_err(index_error)? != marker.summary.expected
    {
        return Err(CommandError::internal(
            "Content index catalog coverage is incomplete",
        ));
    }
    marker.summary.complete = true;
    manifest::write(next, &marker)?;
    repository
        .seal(key, &encode(&marker.summary)?, marker.index_opstamp)
        .map_err(CommandError::from_service_error)?;
    Ok(marker.summary)
}

fn ensure_active(cancel: &AtomicBool) -> Result<(), CommandError> {
    if cancel.load(Ordering::Acquire) {
        return Err(CommandError::cancelled("Content indexing cancelled"));
    }
    Ok(())
}
fn encode(summary: &ContentIndexSummaryDto) -> Result<String, CommandError> {
    serde_json::to_string(summary).map_err(CommandError::from_service_error)
}
fn index_error(error: search::indexer::tantivy_writer::IndexError) -> CommandError {
    tracing::warn!(%error, "Search index operation failed");
    CommandError::internal("Search index operation failed")
}

struct IndexPageContext<'a> {
    source_id: &'a str,
    projection: &'a crate::search_metadata_projection::MetadataProjection,
    repository: ContentIndexRepo<'a>,
    key: &'a str,
    cancel: &'a AtomicBool,
    progress: &'a (dyn Fn(u64, u64) + Sync),
}

fn index_source(
    source: &rusqlite::Connection,
    publication: &Publication<'_>,
    index: &SearchIndex,
    run: IndexPageContext<'_>,
    summary: &mut ContentIndexSummaryDto,
    after: &mut String,
) -> Result<u64, CommandError> {
    let mut context = evidence_access::file_service::SourceReadContext::new(
        source,
        publication.connection,
        publication.root,
        publication.case,
        publication.source,
    )
    .with_read_scope(publication.scope.clone())
    .map_err(CommandError::from_service_error)?;
    let mut writer = index.metadata_writer().map_err(index_error)?;
    index_remaining(&mut context, &mut writer, run, summary, after)?;
    writer.commit().map_err(index_error)
}

fn index_remaining(
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    writer: &mut search::SearchMetadataWriter,
    run: IndexPageContext<'_>,
    summary: &mut ContentIndexSummaryDto,
    after: &mut String,
) -> Result<(), CommandError> {
    loop {
        ensure_active(run.cancel)?;
        let entries = FileRepo::new(context.source_connection())
            .index_page(run.source_id, after, 128)
            .map_err(CommandError::from_service_error)?;
        if entries.is_empty() {
            break;
        }
        let mut statuses = Vec::with_capacity(entries.len());
        for entry in entries {
            ensure_active(run.cancel)?;
            let (status, text) = projection::read(context, &entry, run.cancel)?;
            projection::count(summary, status);
            let global = source_kernel::source_db::encode_source_scoped_id(
                &DataSourceId(run.source_id.into()),
                &entry.id.0,
            );
            let artifacts = ContentIndexRepo::new(context.source_connection())
                .artifact_text(run.source_id, &entry.id.0, &global)
                .map_err(CommandError::from_service_error)?;
            writer
                .add_content_document(&run.projection.entry(&entry)?, &text, &artifacts)
                .map_err(index_error)?;
            after.clone_from(&entry.id.0);
            statuses.push((entry.id.0, status.into()));
        }
        let opstamp = writer.checkpoint().map_err(index_error)?;
        run.repository
            .save_page(run.key, after, &encode(summary)?, &statuses, opstamp)
            .map_err(CommandError::from_service_error)?;
        (run.progress)(projection::processed(summary), summary.expected);
    }
    Ok(())
}
