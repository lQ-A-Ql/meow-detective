use super::{encode, index_error, manifest, projection, ContentIndexError, ContentIndexSummary};
use ::search::SearchIndex;
use persistence_sqlite::repositories::ContentIndexCheckpoint;
use persistence_sqlite::repositories::ContentIndexRepo;
use std::{io::Write, path::Path};

pub(super) enum Prepared {
    Current {
        index: SearchIndex,
        summary: ContentIndexSummary,
    },
    Sealed {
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
    publication: &super::Publication<'_>,
    expected: u64,
) -> Result<Prepared, ContentIndexError> {
    let super::Publication {
        source,
        revision,
        current,
        next,
        key,
        ..
    } = *publication;
    if let Some(stored) = ContentIndexRepo::new(&*connection).checkpoint(key)? {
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
            key,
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
    if stored.sealed {
        if let Some(index) = recover_sealed(stored, current, revision, build_id, &summary)? {
            return Ok(Some(Prepared::Current { index, summary }));
        }
        if recover_sealed(stored, next, revision, build_id, &summary)?.is_some() {
            return Ok(Some(Prepared::Sealed { summary }));
        }
        return Ok(None);
    }
    if !next.is_dir() {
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

fn recover_sealed(
    stored: &ContentIndexCheckpoint,
    path: &Path,
    revision: &str,
    build_id: &str,
    summary: &ContentIndexSummary,
) -> Result<Option<SearchIndex>, ContentIndexError> {
    let Some(marker) = manifest::read(path)? else {
        return Ok(None);
    };
    if marker.build_id != build_id
        || marker.source_revision != revision
        || !summary.complete
        || encode(&marker.summary)? != stored.summary_json
        || marker.index_opstamp != stored.index_opstamp
        || stored.index_generation.as_deref() != Some(marker.index_generation.as_str())
        || projection::processed(summary) != summary.expected
    {
        return Ok(None);
    }
    let index = SearchIndex::open(path).map_err(index_error)?;
    Ok((identity_matches(stored, &index)?
        && index.document_count().map_err(index_error)? == summary.expected)
        .then_some(index))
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
