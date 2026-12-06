use super::{encode, index_error, manifest, projection, CommandError, ContentIndexSummaryDto};
use domain::DataSourceId;
use persistence_source::repositories::content_index_repo::{
    ContentIndexCheckpoint, ContentIndexRepo,
};
use search::SearchIndex;
use std::{io::Write, path::Path};

pub(super) enum Prepared {
    Published {
        index: SearchIndex,
        summary: ContentIndexSummaryDto,
    },
    Build {
        index: SearchIndex,
        summary: ContentIndexSummaryDto,
        after: String,
        build_id: String,
    },
}

pub(super) fn prepare(
    repository: &ContentIndexRepo<'_>,
    source: &DataSourceId,
    revision: &str,
    current: &Path,
    next: &Path,
    expected: u64,
) -> Result<Prepared, CommandError> {
    let key = manifest::fingerprint(&source.0, revision);
    if let Some(stored) = repository
        .checkpoint(&key)
        .map_err(CommandError::from_service_error)?
    {
        if !stored.published {
            if let Some(prepared) = recover(&stored, revision, current, next, expected)? {
                return Ok(prepared);
            }
        }
    }
    if next.exists() {
        let parent = next
            .parent()
            .ok_or_else(|| CommandError::internal("Index workspace has no parent"))?
            .canonicalize()?;
        if next.canonicalize()?.parent() != Some(parent.as_path()) {
            return Err(CommandError::security(
                "Index workspace is outside its managed directory",
            ));
        }
        std::fs::remove_dir_all(next)?;
    }
    let index = SearchIndex::create(next).map_err(index_error)?;
    let build_id = uuid::Uuid::new_v4().to_string();
    let mut file = std::fs::File::create(next.join("content-index-build.json"))?;
    file.write_all(build_id.as_bytes())?;
    file.sync_all()?;
    let summary = ContentIndexSummaryDto {
        expected,
        ..Default::default()
    };
    repository
        .restart(
            &key,
            &source.0,
            revision,
            &encode(&summary)?,
            &build_id,
            index.generation(),
        )
        .map_err(CommandError::from_service_error)?;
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
) -> Result<Option<Prepared>, CommandError> {
    let Some(build_id) = stored.build_id.as_deref() else {
        return Ok(None);
    };
    let summary: ContentIndexSummaryDto =
        serde_json::from_str(&stored.summary_json).map_err(CommandError::from_service_error)?;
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
) -> Result<bool, CommandError> {
    Ok(
        stored.index_generation.as_deref() == Some(index.generation())
            && stored.index_opstamp == index.snapshot_opstamp().map_err(index_error)?,
    )
}
