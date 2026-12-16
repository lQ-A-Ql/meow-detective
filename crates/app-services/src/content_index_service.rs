pub mod coverage;
mod error;
mod manifest;
mod projection;
mod workspace;
use domain::evidence_task::{
    ContentIndexRequest, ContentIndexSummary, EvidenceTaskRequest, TaskInputIdentity,
};
use domain::{CaseId, DataSourceId};
pub use error::ContentIndexError;
use persistence_source::repositories::ContentIndexRepo;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::ContentIndexRepo as CaseContentIndexRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseReadSession;
use persistence_sqlite::CaseReadView;
use persistence_sqlite::CaseWriteSession;
use search::SearchIndex;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub fn build(
    connection: &mut CaseWriteSession,
    root: &Path,
    case: &CaseId,
    input: &crate::evidence_tasks::PreparedTaskInput,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<ContentIndexSummary, ContentIndexError> {
    ensure_active(cancel)?;
    let reference = input.scope().source();
    input.validate_content_index(connection, root, case)?;
    let TaskInputIdentity::Source {
        input_fingerprint: revision,
        ..
    } = input.identity()
    else {
        return Err(ContentIndexError::InvalidInput(
            "Content index requires a source input",
        ));
    };
    let source_id = DataSourceId(reference.source_id.clone());
    let source = source_kernel::source_db::open_ready_source_read_only_by_id(
        connection, root, case, &source_id,
    )?;
    let scope = input.scope();
    let current =
        persistence_source::control::registered_source_index_dir(connection, root, &source_id)?;
    let expected = FileRepo::new(&source.connection).count_by_data_source(&source_id)?;
    let key = manifest::fingerprint(&source_id.0, revision);
    let next = current.with_extension(format!("content-{}", &key[..32]));
    let database = connection
        .database_path()
        .ok_or(ContentIndexError::InvalidWorkspace)?;
    let reader = CaseReadSession::open(&database)?;
    let publication = Publication {
        connection: reader.read(),
        root,
        case,
        source: &source_id,
        scope,
        revision,
        search_revision: import_core::search_metadata_projection::input_revision(
            &source.connection,
        )?,
        current: &current,
        next: &next,
        key: &key,
    };
    let prepared = workspace::prepare(connection, &source_id, revision, &current, &next, expected)?;
    build_prepared(
        connection,
        prepared,
        &source.connection,
        &publication,
        cancel,
        progress,
    )
}

fn build_prepared(
    connection: &mut CaseWriteSession,
    prepared: workspace::Prepared,
    source: &(impl persistence_source::SourceReadAccess + ?Sized),
    publication: &Publication<'_>,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<ContentIndexSummary, ContentIndexError> {
    if let workspace::Prepared::Published { index, summary } = prepared {
        publication.finish(connection, &index)?;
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
    let projection = import_core::search_metadata_projection::MetadataProjection::new(
        publication.scope,
        publication.search_revision.clone(),
    )?;
    let opstamp = index_source(
        source,
        publication,
        &index,
        IndexPageContext {
            source_id: &publication.source.0,
            projection: &projection,
            connection: &mut *connection,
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
        &import_core::search_metadata_projection::input_revision(source)?,
    )?;
    publication.scope.validate_full()?;
    let summary = seal_build(
        connection,
        publication.key,
        publication.next,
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
    publication.replace(connection, publication.next)?;
    Ok(summary)
}

struct Publication<'a> {
    connection: CaseReadView<'a>,
    root: &'a Path,
    case: &'a CaseId,
    source: &'a DataSourceId,
    scope: &'a source_kernel::source_runtime::SourceReadScope,
    revision: &'a str,
    search_revision: String,
    current: &'a Path,
    next: &'a Path,
    key: &'a str,
}

impl Publication<'_> {
    fn replace(
        &self,
        connection: &mut CaseWriteSession,
        next: &Path,
    ) -> Result<(), ContentIndexError> {
        crate::search_service::clear_source_file_search_cache(self.root, &self.source.0)?;
        import_core::import_analysis::replace_index_generation(next, self.current)?;
        let index = SearchIndex::open(self.current).map_err(index_error)?;
        self.finish(connection, &index)
    }

    fn finish(
        &self,
        connection: &mut CaseWriteSession,
        index: &SearchIndex,
    ) -> Result<(), ContentIndexError> {
        let request = EvidenceTaskRequest::ContentIndex(ContentIndexRequest {
            source_revision: self.scope.source().clone(),
        });
        if crate::evidence_tasks::source_fingerprint(
            &self.connection,
            self.root,
            self.case,
            &request,
        )? != self.revision
        {
            return Err(ContentIndexError::InputChanged);
        }
        let control = persistence_source::SourceReadSession::open_registered(
            &self.connection,
            self.root,
            self.source,
        )?;
        import_core::search_metadata_projection::publish_generation(
            &control,
            self.scope,
            self.current,
            &self.search_revision,
            index.generation(),
            index.schema_version(),
        )?;
        self.scope.with_case_fence(connection, |connection| {
            connection.with_immediate_tx(|transaction| {
                CaseContentIndexRepo::new(transaction).publish(self.key)?;
                Ok(())
            })
        })
    }
}

fn seal_build(
    connection: &mut CaseWriteSession,
    key: &str,
    next: &Path,
    index: &SearchIndex,
    mut marker: manifest::Manifest,
) -> Result<ContentIndexSummary, ContentIndexError> {
    if projection::processed(&marker.summary) != marker.summary.expected
        || index.document_count().map_err(index_error)? != marker.summary.expected
    {
        return Err(ContentIndexError::IncompleteCoverage);
    }
    marker.summary.complete = true;
    manifest::write(next, &marker)?;
    connection.with_immediate_tx(|transaction| {
        CaseContentIndexRepo::new(transaction).seal(
            key,
            &encode(&marker.summary)?,
            marker.index_opstamp,
        )?;
        Ok::<_, ContentIndexError>(())
    })?;
    Ok(marker.summary)
}

fn ensure_active(cancel: &AtomicBool) -> Result<(), ContentIndexError> {
    if cancel.load(Ordering::Acquire) {
        return Err(ContentIndexError::Cancelled);
    }
    Ok(())
}
fn encode(summary: &ContentIndexSummary) -> Result<String, ContentIndexError> {
    serde_json::to_string(summary).map_err(ContentIndexError::from)
}
fn index_error(error: search::indexer::tantivy_writer::IndexError) -> ContentIndexError {
    ContentIndexError::Index(error)
}

struct IndexPageContext<'a> {
    source_id: &'a str,
    projection: &'a import_core::search_metadata_projection::MetadataProjection,
    connection: &'a mut CaseWriteSession,
    key: &'a str,
    cancel: &'a AtomicBool,
    progress: &'a (dyn Fn(u64, u64) + Sync),
}

fn index_source(
    source: &(impl persistence_source::SourceReadAccess + ?Sized),
    publication: &Publication<'_>,
    index: &SearchIndex,
    run: IndexPageContext<'_>,
    summary: &mut ContentIndexSummary,
    after: &mut String,
) -> Result<u64, ContentIndexError> {
    let mut context = evidence_access::file_service::SourceReadContext::new_bound(
        source,
        &publication.connection,
        publication.root,
        publication.scope.clone(),
    )?;
    let mut writer = index.metadata_writer().map_err(index_error)?;
    index_remaining(&mut context, &mut writer, run, summary, after)?;
    writer.commit().map_err(index_error)
}

fn index_remaining(
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    writer: &mut search::SearchMetadataWriter,
    run: IndexPageContext<'_>,
    summary: &mut ContentIndexSummary,
    after: &mut String,
) -> Result<(), ContentIndexError> {
    loop {
        ensure_active(run.cancel)?;
        let entries =
            FileRepo::new(&context.source_connection()).index_page(run.source_id, after, 128)?;
        if entries.is_empty() {
            break;
        }
        let mut statuses = Vec::with_capacity(entries.len());
        for entry in entries {
            ensure_active(run.cancel)?;
            let (status, text) = projection::read(context, &entry, run.cancel)?;
            projection::count(summary, status);
            let global = persistence_source::control::encode_source_scoped_id(
                &DataSourceId(run.source_id.into()),
                &entry.id.0,
            );
            let artifacts = ContentIndexRepo::new(&context.source_connection()).artifact_text(
                run.source_id,
                &entry.id.0,
                &global,
            )?;
            writer
                .add_content_document(&run.projection.entry(&entry)?, &text, &artifacts)
                .map_err(index_error)?;
            after.clone_from(&entry.id.0);
            statuses.push((entry.id.0, status.into()));
        }
        let opstamp = writer.checkpoint().map_err(index_error)?;
        run.connection.with_immediate_tx(|transaction| {
            CaseContentIndexRepo::new(transaction).save_page(
                run.key,
                after,
                &encode(summary)?,
                &statuses,
                opstamp,
            )?;
            Ok::<_, ContentIndexError>(())
        })?;
        (run.progress)(projection::processed(summary), summary.expected);
    }
    Ok(())
}
