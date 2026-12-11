use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::AnalysisQuerySource;
use domain::analysis_query::AnalysisParseStatusDto;
use serde_json::Value;
use std::collections::BTreeMap;
pub(super) mod selection;

use selection::{host_config, select, select_counted, Order};

#[derive(Clone)]
pub(super) struct AnalysisArtifactRow {
    pub(super) identity: Option<domain::analysis_query::AnalysisRecordIdentityDto>,
    pub(super) id: String,
    pub(super) source_object_id: Option<String>,
    pub(super) extractor_id: Option<String>,
    pub(super) created_at: String,
    pub(super) attrs: BTreeMap<String, Value>,
}

pub(super) fn count_analysis_artifacts(
    conn: &dyn AnalysisQuerySource,
) -> Result<u64, AnalysisServiceError> {
    Ok(conn.artifacts().count()?)
}

pub(super) fn count_artifacts_by_type(
    conn: &dyn AnalysisQuerySource,
    artifact_type: &str,
) -> Result<u64, AnalysisServiceError> {
    Ok(conn.artifacts().count_for_family(Some(artifact_type))?)
}

pub(super) fn count_artifacts_by_family_prefix(
    conn: &dyn AnalysisQuerySource,
    prefix: &str,
) -> Result<u64, AnalysisServiceError> {
    let prefix = prefix.to_ascii_lowercase();
    sum_type_counts(conn, |family| {
        family.to_ascii_lowercase().starts_with(&prefix)
    })
}

fn sum_type_counts(
    conn: &dyn AnalysisQuerySource,
    include: impl Fn(&str) -> bool,
) -> Result<u64, AnalysisServiceError> {
    conn.artifacts()
        .count_by_family()?
        .into_iter()
        .filter(|(family, _)| include(family))
        .try_fold(0u64, |total, (_, count)| {
            total.checked_add(count).ok_or_else(|| {
                AnalysisServiceError::Other("artifact type count total overflowed".into())
            })
        })
}

pub(super) fn query_artifact_rows(
    conn: &dyn AnalysisQuerySource,
    families: &[&str],
    offset: u64,
    limit: u32,
) -> Result<Vec<AnalysisArtifactRow>, AnalysisServiceError> {
    select(conn, families, |_| true, Order::Created, offset, limit)
}

pub(super) fn query_artifact_rows_created_window(
    conn: &dyn AnalysisQuerySource,
    family: &str,
    offset: u64,
    limit: u32,
) -> Result<Vec<AnalysisArtifactRow>, AnalysisServiceError> {
    conn.artifacts()
        .list_by_family_created_window(family, offset, limit)?
        .into_iter()
        .map(|artifact| selection::row(conn, artifact))
        .collect::<Result<_, _>>()
}

pub(super) fn query_evtx_artifact_rows(
    conn: &dyn AnalysisQuerySource,
    families: &[&str],
    offset: u64,
    limit: u32,
) -> Result<Vec<AnalysisArtifactRow>, AnalysisServiceError> {
    select(conn, families, |_| true, Order::Event, offset, limit)
}

pub(super) fn query_linux_system_config_by_kind_paged(
    conn: &dyn AnalysisQuerySource,
    config_kind: &str,
    offset: u64,
    limit: u32,
) -> Result<(u64, Vec<AnalysisArtifactRow>), AnalysisServiceError> {
    select_counted(
        conn,
        &["LinuxSystemConfig"],
        |artifact| host_config(artifact, config_kind),
        Order::Id,
        offset,
        limit,
    )
}

pub(super) fn query_evtx_artifact_page(
    conn: &dyn AnalysisQuerySource,
    family: &str,
    kinds: Option<&[&str]>,
    offset: u64,
    limit: u32,
    mut observe: impl FnMut(&domain::Artifact),
) -> Result<Vec<AnalysisArtifactRow>, AnalysisServiceError> {
    select_counted(
        conn,
        &[family],
        |artifact| {
            observe(artifact);
            kinds.is_none_or(|kinds| {
                artifact
                    .attrs
                    .get("kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kinds.contains(&kind))
            })
        },
        Order::Event,
        offset,
        limit,
    )
    .map(|(_, rows)| rows)
}

pub(super) fn status_from_total(total: u64) -> AnalysisParseStatusDto {
    if total > 0 {
        AnalysisParseStatusDto::Parsed
    } else {
        AnalysisParseStatusDto::NotFound
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/extraction/artifact_query.rs"]
mod tests;
