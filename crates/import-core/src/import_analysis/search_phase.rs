#[cfg(windows)]
use std::time::Duration;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

use crate::search_metadata_projection::{
    input_revision as search_input_revision, publish_generation, MetadataProjection,
    SearchProjectionMarker,
};
use persistence_source::store::ScanDirection;
use search::{SearchIndex, SearchMetadataWriter};

use super::{
    options::{SearchIndexPhaseOptions, SearchIndexPhaseStats},
    search_content::ContentSampler,
    search_index_gate::{evict_search_index_readers, quiesce_search_index_dir},
    ImportAnalysisError, ImportAnalysisMode, SampledSearchContent, SearchIndexBuildLock,
};

const SEARCH_METADATA_PAGE_SIZE: u64 = 1_000;
#[cfg(windows)]
const TRANSIENT_FS_RETRY_DELAYS_MS: &[u64] = &[10, 20, 40, 80, 160, 320, 640, 1000];

pub struct SearchIndexPublication {
    pub stats: SearchIndexPhaseStats,
    pub marker: SearchProjectionMarker,
    pub sampled: Option<SampledSearchContent>,
}

pub fn run_search_index_phase(
    options: SearchIndexPhaseOptions,
) -> Result<SearchIndexPhaseStats, ImportAnalysisError> {
    run_search_index_phase_with_page_size(options, SEARCH_METADATA_PAGE_SIZE)
}

fn run_search_index_phase_with_page_size(
    options: SearchIndexPhaseOptions,
    page_size: u64,
) -> Result<SearchIndexPhaseStats, ImportAnalysisError> {
    run_index(options, page_size, ImportAnalysisMode::MetadataOnly).map(|result| result.stats)
}

pub fn run_search_index_phase_for_mode(
    options: SearchIndexPhaseOptions,
    mode: ImportAnalysisMode,
) -> Result<SearchIndexPublication, ImportAnalysisError> {
    run_index(options, SEARCH_METADATA_PAGE_SIZE, mode)
}

fn run_index(
    options: SearchIndexPhaseOptions,
    page_size: u64,
    mode: ImportAnalysisMode,
) -> Result<SearchIndexPublication, ImportAnalysisError> {
    if !(1..=4000).contains(&page_size) {
        return Err(ImportAnalysisError::Other(
            "Invalid metadata page size".into(),
        ));
    }
    ensure_not_cancelled(&options)?;
    let _publication = SearchIndexBuildLock::acquire(&options.index_dir)?;
    let _budget = source_kernel::resources::pool_for(options.publication_lease.as_ref())
        .acquire_blocking(
            source_kernel::resources::Resources {
                bytes: 128 * source_kernel::resources::MIB
                    + if mode.allows_content() {
                        2 * infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES
                    } else {
                        0
                    },
                workers: u64::from(mode.allows_content()),
                ..Default::default()
            },
            &options.cancel_token,
        )
        .map_err(|e| ImportAnalysisError::Io(e.into_io()))?;
    reconcile_index_generation(&options.index_dir)?;
    ensure_not_cancelled(&options)?;
    let connection = persistence_source::control::open_source_database_read_only(&options.db_path)?;
    options.scope.validate_full()?;
    let projection = MetadataProjection::new(&options.scope, search_input_revision(&connection)?)?;
    projection
        .validate(&options.data_source_id, projection.revision())
        .map_err(|error| ImportAnalysisError::Other(error.to_string()))?;
    let next_index_dir = next_index_dir(&options.index_dir);
    let mut build = IndexBuildGuard::prepare(next_index_dir.clone())?;
    let index = SearchIndex::create(&next_index_dir)
        .map_err(|error| ImportAnalysisError::Other(format!("Create search index: {error}")))?;
    let mut writer = index
        .metadata_writer_for_new_generation()
        .map_err(|error| ImportAnalysisError::Other(format!("Open search writer: {error}")))?;
    let mut sampler = mode
        .allows_content()
        .then(|| ContentSampler::open(&options, mode))
        .transpose()?;
    let mut stats = index_catalog_rows(
        &options,
        &projection,
        page_size,
        &mut writer,
        sampler.as_mut(),
    )?;
    writer
        .commit()
        .map_err(|error| ImportAnalysisError::Other(format!("Commit search index: {error}")))?;
    stats.skipped_count = stats
        .eligible_count
        .saturating_sub(stats.indexed_count.saturating_add(stats.failed_count));
    let committed = index.document_count().map_err(|error| {
        ImportAnalysisError::Other(format!("Count committed search documents: {error}"))
    })?;
    if committed != stats.eligible_count {
        return Err(ImportAnalysisError::Other(
            "Committed search generation does not cover the catalog".into(),
        ));
    }
    let generation = index.generation().to_owned();
    let schema_version = index.schema_version();
    drop(index);
    projection
        .validate(
            &options.data_source_id,
            &search_input_revision(&connection)?,
        )
        .map_err(|_| ImportAnalysisError::Other("Search projection input changed".into()))?;
    if let Some(lease) = &options.publication_lease {
        lease.validate()?;
    }
    options.scope.validate_full()?;
    ensure_not_cancelled(&options)?;
    replace_index_generation(&next_index_dir, &options.index_dir)?;
    build.mark_published();
    let marker = publish_generation(
        &connection,
        &options.scope,
        &options.index_dir,
        projection.revision(),
        &generation,
        schema_version,
    )?;
    Ok(SearchIndexPublication {
        stats,
        marker,
        sampled: sampler.map(ContentSampler::finish),
    })
}

fn index_catalog_rows(
    options: &SearchIndexPhaseOptions,
    projection: &MetadataProjection,
    page_size: u64,
    writer: &mut SearchMetadataWriter,
    mut sampler: Option<&mut ContentSampler>,
) -> Result<SearchIndexPhaseStats, ImportAnalysisError> {
    let source = persistence_source::runtime::open_source_read_only(
        &options.case_root,
        &options.data_source_id.0,
    )?;
    let snapshot = source.snapshot();
    let expected = source.catalog_count(&snapshot, &options.data_source_id.0)?;
    let mut stats = SearchIndexPhaseStats::default();
    let mut cursor = None;
    loop {
        ensure_not_cancelled(options)?;
        let page = source
            .catalog_list_all(
                &snapshot,
                &options.data_source_id.0,
                cursor.as_deref(),
                ScanDirection::Forward,
                page_size as usize,
            )
            .map_err(|error| ImportAnalysisError::Other(error.to_string()))?;
        if page.records.is_empty() {
            break;
        }
        stats.eligible_count = stats
            .eligible_count
            .saturating_add(page.records.len() as u64);
        let mut documents = Vec::with_capacity(page.records.len());
        for record in page.records {
            let entry = persistence_source::repositories::file_entry(record);
            let document = projection
                .entry(&entry)
                .map_err(|error| ImportAnalysisError::Other(error.to_string()))?;
            let text = if let Some(sampler) = sampler.as_deref_mut() {
                ensure_not_cancelled(options)?;
                sampler.sample(&entry)?
            } else {
                None
            };
            if let Some(text) = text {
                writer
                    .add_content_document(&document, &text, "")
                    .map_err(|error| {
                        ImportAnalysisError::Other(format!("Write sampled search content: {error}"))
                    })?;
                stats.indexed_count += 1;
            } else {
                documents.push(document);
            }
        }
        stats.indexed_count =
            stats
                .indexed_count
                .saturating_add(writer.add_documents(&documents).map_err(|error| {
                    ImportAnalysisError::Other(format!("Write search metadata: {error}"))
                })?);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    if stats.eligible_count != expected {
        return Err(ImportAnalysisError::Other(
            "Search input traversal did not cover the catalog snapshot".into(),
        ));
    }
    Ok(stats)
}

struct IndexBuildGuard {
    path: PathBuf,
    published: bool,
}

impl IndexBuildGuard {
    fn prepare(path: PathBuf) -> Result<Self, ImportAnalysisError> {
        reset_build_directory(&path)?;
        Ok(Self {
            path,
            published: false,
        })
    }

    fn mark_published(&mut self) {
        self.published = true;
    }
}

impl Drop for IndexBuildGuard {
    fn drop(&mut self) {
        if !self.published && self.path.exists() {
            if let Err(error) = retry_transient_fs(None, || fs::remove_dir_all(&self.path)) {
                tracing::warn!(
                    path = %self.path.display(),
                    error = %error,
                    "Failed to clean an unpublished search index generation"
                );
            }
        }
    }
}

fn next_index_dir(index_dir: &Path) -> PathBuf {
    index_dir.with_extension("next")
}

fn previous_index_dir(index_dir: &Path) -> PathBuf {
    index_dir.with_extension("previous")
}

fn reset_build_directory(path: &Path) -> Result<(), ImportAnalysisError> {
    if path.try_exists().map_err(ImportAnalysisError::Io)? {
        retry_transient_fs(None, || fs::remove_dir_all(path)).map_err(ImportAnalysisError::Io)?;
    }
    Ok(())
}

fn reconcile_index_generation(current: &Path) -> Result<(), ImportAnalysisError> {
    let previous = previous_index_dir(current);
    let next = next_index_dir(current);
    let current_exists = current.try_exists().map_err(ImportAnalysisError::Io)?;
    let previous_exists = previous.try_exists().map_err(ImportAnalysisError::Io)?;
    let next_exists = next.try_exists().map_err(ImportAnalysisError::Io)?;
    if !previous_exists && !next_exists {
        return Ok(());
    }
    let _gate = quiesce_search_index_dir(current).map_err(ImportAnalysisError::Io)?;
    if !current_exists && previous_exists {
        retry_transient_fs(Some(current), || fs::rename(&previous, current))
            .map_err(ImportAnalysisError::Io)?;
    } else if current_exists && previous_exists {
        retry_transient_fs(Some(current), || fs::remove_dir_all(&previous))
            .map_err(ImportAnalysisError::Io)?;
    }
    if next_exists {
        retry_transient_fs(Some(current), || fs::remove_dir_all(&next))
            .map_err(ImportAnalysisError::Io)?;
    }
    Ok(())
}

pub fn replace_index_generation(next: &Path, current: &Path) -> Result<(), ImportAnalysisError> {
    let _gate = quiesce_search_index_dir(current).map_err(ImportAnalysisError::Io)?;
    let previous = previous_index_dir(current);
    if previous.try_exists().map_err(ImportAnalysisError::Io)? {
        retry_transient_fs(Some(current), || fs::remove_dir_all(&previous))
            .map_err(ImportAnalysisError::Io)?;
    }
    let had_current = current.try_exists().map_err(ImportAnalysisError::Io)?;
    if had_current {
        retry_transient_fs(Some(current), || fs::rename(current, &previous))
            .map_err(ImportAnalysisError::Io)?;
    }
    if let Err(error) = retry_transient_fs(Some(current), || fs::rename(next, current)) {
        if had_current {
            let _ = retry_transient_fs(Some(current), || fs::rename(&previous, current));
        }
        return Err(ImportAnalysisError::Io(error));
    }
    if let Err(error) =
        SearchIndex::open(current).and_then(|index| index.validate_file_search_schema())
    {
        let _ = retry_transient_fs(Some(current), || fs::remove_dir_all(current));
        if had_current {
            let _ = retry_transient_fs(Some(current), || fs::rename(&previous, current));
        }
        return Err(ImportAnalysisError::Other(format!(
            "Published search index validation failed: {error}"
        )));
    }
    if had_current {
        if let Err(error) = retry_transient_fs(Some(current), || fs::remove_dir_all(&previous)) {
            tracing::warn!(
                path = %previous.display(),
                error = %error,
                "Published search index is active, but its previous generation remains"
            );
        }
    }
    Ok(())
}

#[cfg(windows)]
fn retry_transient_fs(
    index_dir: Option<&Path>,
    mut op: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    for delay_ms in TRANSIENT_FS_RETRY_DELAYS_MS {
        match op() {
            Err(error) if is_transient_windows_fs_error(&error) => {
                if let Some(dir) = index_dir {
                    let _ = evict_search_index_readers(dir);
                }
                std::thread::sleep(Duration::from_millis(*delay_ms));
            }
            result => return result,
        }
    }
    op()
}

#[cfg(not(windows))]
fn retry_transient_fs(
    _index_dir: Option<&Path>,
    mut op: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    op()
}

#[cfg(windows)]
fn is_transient_windows_fs_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
    ) || matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145))
}

fn ensure_not_cancelled(options: &SearchIndexPhaseOptions) -> Result<(), ImportAnalysisError> {
    if options.cancel_token.load(Ordering::Relaxed) {
        Err(ImportAnalysisError::Other(
            "Search indexing cancelled by user".to_string(),
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/import_analysis/search_batch_experiment.rs"]
mod tests;
