use std::collections::HashMap;

use domain::analysis_query::{
    AnalysisParseStatusDto, KubernetesClusterArtifactDto, KubernetesClusterNodeDto,
    KubernetesClusterSummaryDto,
};
use domain::{CaseId, DataSourceId};
use persistence_source::analysis_results::{read_analysis_result, AnalysisResultError};
use persistence_sqlite::repositories::{
    DataSourceRepo, LinuxTopologyScopeRepo, SourceRevisionRepo, StructureReceiptRepo,
};
use serde_json::Value;

use super::kubernetes_inventory::discover_kubernetes_member_artifacts_cached;
use super::{ClusterServiceError, Result, TopologyScopeKind};

const KUBERNETES_ADAPTER_ID: &str = "kubernetes-metadata";

pub fn get_source_kubernetes_cluster_summary(
    case_connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<KubernetesClusterSummaryDto> {
    let scope_repo = LinuxTopologyScopeRepo::new(case_connection);
    let Some(scope) = scope_repo.find_for_source(
        &case_id.0,
        &data_source_id.0,
        TopologyScopeKind::Kubernetes.as_str(),
    )?
    else {
        return Ok(not_found_summary(data_source_id));
    };

    let sources = DataSourceRepo::new(case_connection).find_by_case(case_id)?;
    let source_names = sources
        .into_iter()
        .map(|source| (source.id.0, source.name))
        .collect::<HashMap<_, _>>();
    let member_ids =
        DataSourceRepo::new(case_connection).find_ids_by_topology_scope(case_id, &scope.id)?;
    let mut nodes = Vec::with_capacity(member_ids.len());
    let mut artifacts = Vec::new();
    let mut control_plane_member_count = 0u32;
    let mut used_analysis_result = false;
    let mut diagnostics = Vec::new();
    for member_id in member_ids {
        let (node, member_artifacts, from_result, member_diags) = load_member_summary(
            case_connection,
            case_root,
            case_id,
            &member_id,
            &source_names,
        )?;
        used_analysis_result |= from_result;
        control_plane_member_count += u32::from(node.control_plane);
        nodes.push(node);
        artifacts.extend(member_artifacts);
        diagnostics.extend(member_diags);
    }
    let artifact_count = artifacts.len() as u64;
    if !used_analysis_result {
        diagnostics.push(
            "cluster identity is not yet proven from etcd cluster ID and PKI fingerprints"
                .to_string(),
        );
    }
    if scope.status != "ready" {
        diagnostics.push(format!(
            "Kubernetes scope status is {}; member identity remains candidate",
            scope.status
        ));
    }
    Ok(KubernetesClusterSummaryDto {
        status: summary_status(&nodes, artifact_count),
        scope_id: Some(scope.id),
        scope_name: Some(scope.name),
        selected_data_source_id: data_source_id.0.clone(),
        expected_member_count: scope.member_count,
        ready_member_count: if scope.status == "ready" {
            scope.member_count
        } else {
            0
        },
        control_plane_member_count,
        artifact_count,
        nodes,
        artifacts,
        diagnostics,
    })
}

fn load_member_summary(
    case_connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    member_id: &DataSourceId,
    source_names: &HashMap<String, String>,
) -> Result<(
    KubernetesClusterNodeDto,
    Vec<KubernetesClusterArtifactDto>,
    bool,
    Vec<String>,
)> {
    let source_name = source_names
        .get(&member_id.0)
        .cloned()
        .unwrap_or_else(|| member_id.0.clone());
    let mut fallback_diag = Vec::new();
    let revision = match SourceRevisionRepo::new(case_connection).current(&case_id.0, &member_id.0)
    {
        Ok((revision, _)) => Some(revision),
        Err(error) if error.is_not_found() => None,
        Err(error) => return Err(ClusterServiceError::Db(error)),
    };
    if let Some(revision) = revision {
        let confirmed = StructureReceiptRepo::new(case_connection)
            .latest_confirmed_snapshot_for_source_adapter(&revision, KUBERNETES_ADAPTER_ID)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        if let Some(receipt) = confirmed {
            match read_analysis_result(case_root, &revision, &receipt.id) {
                Ok(stored)
                    if stored.receipt == receipt && stored.receipt.source_revision == revision =>
                {
                    match super::kubernetes_analysis_pages::read_artifact_summaries(
                        case_root,
                        &revision,
                        &stored.receipt,
                        &stored.output,
                    )? {
                        super::kubernetes_analysis_pages::ArtifactSummariesRead::Loaded(
                            raw_artifacts,
                        ) => {
                            let (node, artifacts) = node_from_analysis_output(
                                member_id,
                                source_name,
                                &stored.output,
                                &raw_artifacts,
                            )?;
                            return Ok((node, artifacts, true, Vec::new()));
                        }
                        super::kubernetes_analysis_pages::ArtifactSummariesRead::Stale => {
                            fallback_diag.push(format!(
                                "{}: published kubernetes-metadata summary pages are stale for revision {}; using candidate inventory",
                                member_id.0, revision.revision
                            ));
                        }
                    }
                }
                Ok(_) => {
                    return Err(ClusterServiceError::Db(
                        persistence_sqlite::DbError::System(format!(
                            "confirmed kubernetes-metadata receipt mismatch for {} revision {}",
                            member_id.0, revision.revision
                        )),
                    ));
                }
                Err(
                    AnalysisResultError::SourceChanged | AnalysisResultError::GenerationRetired,
                ) => {
                    fallback_diag.push(format!(
                        "{}: published kubernetes-metadata result is stale for revision {}; using candidate inventory",
                        member_id.0, revision.revision
                    ));
                }
                Err(error) => {
                    return Err(ClusterServiceError::Db(
                        persistence_sqlite::DbError::System(error.to_string()),
                    ));
                }
            }
        }
    }
    let ready = source_kernel::source_db::open_ready_source_read_only_by_id(
        case_connection,
        case_root,
        case_id,
        member_id,
    )
    .map_err(|error| ClusterServiceError::Db(error.into_db_error()))?;
    let inventory = discover_kubernetes_member_artifacts_cached(
        case_root,
        &ready.connection,
        &case_id.0,
        &ready.data_source_id,
    )?;
    let (node, artifacts) = summarize_member(&inventory, source_names);
    Ok((node, artifacts, false, fallback_diag))
}

pub(super) fn node_from_analysis_output(
    member_id: &DataSourceId,
    source_name: String,
    output: &Value,
    raw_artifacts: &[Value],
) -> Result<(KubernetesClusterNodeDto, Vec<KubernetesClusterArtifactDto>)> {
    let control_plane = output
        .get("controlPlaneObserved")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let node_name = output
        .get("nodeName")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string);
    let (artifacts, parsed_count, partial_count, failed_count) =
        map_artifact_outputs(member_id, raw_artifacts);
    let artifact_count = artifacts.len() as u64;
    if let Some(expected) = output
        .pointer("/inventory/artifactCount")
        .and_then(Value::as_u64)
    {
        if expected != artifact_count {
            return Err(ClusterServiceError::Db(
                persistence_sqlite::DbError::System(
                    "kubernetes-metadata inventory.artifactCount mismatch".to_string(),
                ),
            ));
        }
    }
    let status = output
        .get("status")
        .and_then(Value::as_str)
        .map(|s| parse_status_value(Some(s)))
        .unwrap_or_else(|| {
            derive_node_status(artifact_count, parsed_count, partial_count, failed_count)
        });
    if status == AnalysisParseStatusDto::Parsed && (partial_count > 0 || failed_count > 0) {
        return Err(ClusterServiceError::Db(
            persistence_sqlite::DbError::System(
                "kubernetes-metadata status parsed conflicts with partial/failed artifacts"
                    .to_string(),
            ),
        ));
    }
    let diagnostics = string_vec(output.get("diagnostics"));
    let node = KubernetesClusterNodeDto {
        data_source_id: member_id.0.clone(),
        source_name,
        node_name,
        control_plane,
        artifact_count,
        parsed_artifact_count: parsed_count,
        failed_artifact_count: failed_count,
        status,
        diagnostics,
    };
    Ok((node, artifacts))
}

fn map_artifact_outputs(
    member_id: &DataSourceId,
    raw_artifacts: &[Value],
) -> (Vec<KubernetesClusterArtifactDto>, u64, u64, u64) {
    let mut parsed_count = 0u64;
    let mut partial_count = 0u64;
    let mut failed_count = 0u64;
    let mut artifacts = Vec::with_capacity(raw_artifacts.len());
    for item in raw_artifacts {
        let status = parse_status_value(item.get("status").and_then(Value::as_str));
        match status {
            AnalysisParseStatusDto::Parsed => parsed_count += 1,
            AnalysisParseStatusDto::Partial => {
                parsed_count += 1;
                partial_count += 1;
            }
            AnalysisParseStatusDto::Failed => failed_count += 1,
            _ => {}
        }
        let item_diags = string_vec(item.get("diagnostics"));
        let detail = item
            .get("summary")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| (!item_diags.is_empty()).then(|| item_diags.join("; ")));
        artifacts.push(KubernetesClusterArtifactDto {
            data_source_id: item
                .get("sourceId")
                .and_then(Value::as_str)
                .unwrap_or(&member_id.0)
                .to_string(),
            file_id: item
                .get("fileId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            path: item
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            kind: item
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
            deleted: item
                .get("deleted")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            encrypted: item
                .get("encrypted")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            status,
            detail,
            diagnostics: item_diags,
        });
    }
    (artifacts, parsed_count, partial_count, failed_count)
}

fn parse_status_value(value: Option<&str>) -> AnalysisParseStatusDto {
    match value {
        Some("parsed") => AnalysisParseStatusDto::Parsed,
        Some("partial") => AnalysisParseStatusDto::Partial,
        Some("failed") => AnalysisParseStatusDto::Failed,
        Some("candidate" | "candidate_found") => AnalysisParseStatusDto::CandidateFound,
        Some("not_parsed") => AnalysisParseStatusDto::NotParsed,
        Some("unavailable") => AnalysisParseStatusDto::Unavailable,
        Some("not_found") => AnalysisParseStatusDto::NotFound,
        _ => AnalysisParseStatusDto::CandidateFound,
    }
}

fn derive_node_status(
    artifact_count: u64,
    parsed_count: u64,
    partial_count: u64,
    failed_count: u64,
) -> AnalysisParseStatusDto {
    if artifact_count == 0 {
        AnalysisParseStatusDto::NotFound
    } else if partial_count > 0 || (parsed_count > 0 && failed_count > 0) {
        AnalysisParseStatusDto::Partial
    } else if failed_count > 0 && parsed_count == 0 {
        AnalysisParseStatusDto::Failed
    } else if parsed_count > 0 {
        AnalysisParseStatusDto::Parsed
    } else {
        AnalysisParseStatusDto::CandidateFound
    }
}

fn summary_status(
    nodes: &[KubernetesClusterNodeDto],
    artifact_count: u64,
) -> AnalysisParseStatusDto {
    if artifact_count == 0 {
        return AnalysisParseStatusDto::NotFound;
    }
    let any_partial = nodes
        .iter()
        .any(|n| n.status == AnalysisParseStatusDto::Partial);
    let any_parsed = nodes.iter().any(|n| n.parsed_artifact_count > 0);
    let any_failed = nodes
        .iter()
        .any(|n| n.status == AnalysisParseStatusDto::Failed);
    let all_parsed = nodes
        .iter()
        .all(|n| n.artifact_count == 0 || n.status == AnalysisParseStatusDto::Parsed);
    if all_parsed && any_parsed {
        AnalysisParseStatusDto::Parsed
    } else if any_partial || (any_parsed && any_failed) {
        AnalysisParseStatusDto::Partial
    } else if any_failed && !any_parsed {
        AnalysisParseStatusDto::Failed
    } else if any_parsed {
        AnalysisParseStatusDto::Partial
    } else {
        AnalysisParseStatusDto::CandidateFound
    }
}

fn string_vec(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn summarize_member(
    member: &super::kubernetes_inventory::KubernetesMemberArtifactInventory,
    source_names: &HashMap<String, String>,
) -> (KubernetesClusterNodeDto, Vec<KubernetesClusterArtifactDto>) {
    let control_plane = member.control_plane_observed;
    let artifact_count = member.artifacts.len() as u64;
    let source_name = source_names
        .get(&member.data_source_id.0)
        .cloned()
        .unwrap_or_else(|| member.data_source_id.0.clone());
    let mut diagnostics = if control_plane {
        vec!["control-plane evidence is present; node identity is not yet proven".to_string()]
    } else {
        vec!["no control-plane evidence was discovered in this source".to_string()]
    };
    if member.truncated {
        diagnostics.push(format!(
            "artifact inventory contains {} candidates; {} retained from {} catalog entries",
            member.matched_entries,
            member.artifacts.len(),
            member.scanned_entries,
        ));
    }
    let node = KubernetesClusterNodeDto {
        data_source_id: member.data_source_id.0.clone(),
        source_name,
        node_name: None,
        control_plane,
        artifact_count,
        parsed_artifact_count: 0,
        failed_artifact_count: 0,
        status: if artifact_count > 0 {
            AnalysisParseStatusDto::CandidateFound
        } else {
            AnalysisParseStatusDto::NotFound
        },
        diagnostics,
    };
    let artifacts = member
        .artifacts
        .iter()
        .map(|artifact| KubernetesClusterArtifactDto {
            data_source_id: artifact.data_source_id.0.clone(),
            file_id: artifact.file_id.0.clone(),
            path: artifact.path.clone(),
            kind: artifact.kind.as_str().to_string(),
            size: artifact.size,
            deleted: artifact.deleted,
            encrypted: artifact.encrypted,
            status: AnalysisParseStatusDto::CandidateFound,
            detail: Some("candidate discovered; content parser is available on demand".to_string()),
            diagnostics: Vec::new(),
        })
        .collect();
    (node, artifacts)
}

fn not_found_summary(data_source_id: &DataSourceId) -> KubernetesClusterSummaryDto {
    KubernetesClusterSummaryDto {
        status: AnalysisParseStatusDto::NotFound,
        scope_id: None,
        scope_name: None,
        selected_data_source_id: data_source_id.0.clone(),
        expected_member_count: 0,
        ready_member_count: 0,
        control_plane_member_count: 0,
        artifact_count: 0,
        nodes: Vec::new(),
        artifacts: Vec::new(),
        diagnostics: vec!["data source is not assigned to a Kubernetes cluster".to_string()],
    }
}
