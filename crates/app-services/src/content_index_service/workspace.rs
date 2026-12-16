use super::{encode, index_error, manifest, projection, ContentIndexError, ContentIndexSummary};
use ::search::SearchIndex;
use domain::DataSourceId;
use persistence_sqlite::repositories::ContentIndexCheckpoint;
use persistence_sqlite::repositories::ContentIndexRepo;
use std::{io::Write, path::Path};

pub(super) enum Prepared {
    Published {
        index: SearchIndex,
        summary: ContentIndexSummary,
    },
    Build {
        index: SearchIndex,
        summary: ContentIndexSummary,
        after: String,
        build_id: String,
    },
}

pub(super) fn prepare(
    connection: &mut persistence_sqlite::CaseWriteSession,
    source: &DataSourceId,
    revision: &str,
    current: &Path,
    next: &Path,
    expected: u64,
) -> Result<Prepared, ContentIndexError> {
    let key = manifest::fingerprint(&source.0, revision);
    if let Some(stored) = ContentIndexRepo::new(&*connection).checkpoint(&key)? {
        if !stored.published {
            if let Some(prepared) = recover(&stored, revision, current, next, expected)? {
                return Ok(prepared);
            }
        }
    }
    if next.exists() {
        let parent = next
            .parent()
            .ok_or(ContentIndexError::InvalidWorkspace)?
            .canonicalize()?;
        if next.canonicalize()?.parent() != Some(parent.as_path()) {
            return Err(ContentIndexError::InvalidWorkspace);
        }
        std::fs::remove_dir_all(next)?;
    }
    let index = SearchIndex::create(next).map_err(index_error)?;
    let build_id = uuid::Uuid::new_v4().to_string();
    let mut file = std::fs::File::create(next.join("content-index-build.json"))?;
    file.write_all(build_id.as_bytes())?;
    file.sync_all()?;
    let summary = ContentIndexSummary {
        expected,
        ..Default::default()
    };
    connection.with_immediate_tx(|transaction| {
        ContentIndexRepo::new(transaction).restart(
            &key,
            &source.0,
            revision,
            &encode(&summary)?,
            &build_id,
            index.generation(),
        )?;
        Ok::<_, ContentIndexError>(())
    })?;
    Ok(Prepared::Build {
        index,
        summary,
        after: String::new(),
        build_id,
    })
}

fn recover(
    stored: &ContentIndexCheckpoint,
    revision: &str,
    current: &Path,
    next: &Path,
    expected: u64,
) -> Result<Option<Prepared>, ContentIndexError> {
    let Some(build_id) = stored.build_id.as_deref() else {
        return Ok(None);
    };
    let summary: ContentIndexSummary = serde_json::from_str(&stored.summary_json)?;
    if summary.expected != expected {
        return Ok(None);
    }
    if stored.sealed && current.is_dir() {
        if let Some(marker) = manifest::read(current)? {
            let index = SearchIndex::open(current).map_err(index_error)?;
            if marker.build_id == build_id
                && marker.source_revision == revision
                && marker.summary.complete
                && marker.index_generation == index.generation()
                && marker.index_opstamp == stored.index_opstamp
                && encode(&marker.summary)? == stored.summary_json
                && identity_matches(stored, &index)?
                && index.document_count().map_err(index_error)? == expected
            {
                return Ok(Some(Prepared::Published {
                    index,
                    summary: marker.summary,
                }));
            }
        }
    }
    if stored.sealed || !next.is_dir() {
        return Ok(None);
    }
    if std::fs::read_to_string(next.join("content-index-build.json"))? != build_id {
        return Ok(None);
    }
    let index = SearchIndex::open(next).map_err(index_error)?;
    if !identity_matches(stored, &index)?
        || index.document_count().map_err(index_error)? != projection::processed(&summary)
    {
        return Ok(None);
    }
    Ok(Some(Prepared::Build {
        index,
        summary,
        after: stored.after_id.clone(),
        build_id: build_id.into(),
    }))
}

fn identity_matches(
    stored: &ContentIndexCheckpoint,
    index: &SearchIndex,
) -> Result<bool, ContentIndexError> {
    Ok(
        stored.index_generation.as_deref() == Some(index.generation())
            && stored.index_opstamp == index.snapshot_opstamp().map_err(index_error)?,
    )
}
