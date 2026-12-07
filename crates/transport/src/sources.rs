use domain::source_query as model;
use prost::Message;

use crate::{
    proto::meow::{common::v1 as common, sources::v1 as wire},
    CommandError,
};

pub fn run_reference(value: model::RunReference) -> wire::RunReference {
    wire::RunReference {
        run_id: value.run_id,
        attempt_id: value.attempt_id,
        state: value.state.as_str().into(),
    }
}

pub fn source_summary(value: model::DataSourceSummary) -> wire::DataSourceSummary {
    wire::DataSourceSummary {
        id: value.id,
        name: value.name,
        kind: value.kind,
        source_path: value.source_path,
        imported_at: value.imported_at,
        file_count: value.file_count,
        storage_model: value.storage_model,
        source_db_rel_path: value.source_db_rel_path,
        index_rel_path: value.index_rel_path,
        staging_rel_path: value.staging_rel_path,
        platform: value.platform,
        profile: value.profile,
        import_state: value.import_state,
        schema_version: value.schema_version,
        last_error: value.last_error,
        structure_run: value.structure_run.map(run_reference),
        catalog_version: value.catalog_version,
        source_hash: value.source_hash,
        hash_status: value.hash_status,
        original_disk_sha256: value.original_disk_sha256,
        original_disk_hash_status: value.original_disk_hash_status,
        canonical_path: value.canonical_path,
        evidence_size: value.evidence_size,
        reader_kind: value.reader_kind,
        provenance_status: value.provenance_status,
        warnings: value.warnings,
        partitions: value.partitions.into_iter().map(partition).collect(),
        gpt_disk_guid: value.gpt_disk_guid,
        linux_root_mounts: value
            .linux_root_mounts
            .into_iter()
            .map(root_mount)
            .collect(),
        derivation: value.derivation.map(derivation),
        capture: value.capture.map(|capture| common::SourceCaptureRef {
            source: Some(crate::binding::revision_to_proto(&capture.source)),
            acquisition_id: capture.acquisition_id.0,
        }),
        catalog_generation: value.catalog_generation,
    }
}

fn partition(value: model::DataSourcePartition) -> wire::DataSourcePartition {
    wire::DataSourcePartition {
        index: value.index,
        name: value.name,
        kind_label: value.kind_label,
        status: value.status,
        offset: value.offset,
        length: value.length,
        type_guid: value.type_guid,
        gpt_partition_uuid: value.gpt_partition_uuid,
        filesystem_uuid: value.filesystem_uuid,
        filesystem: value.filesystem,
        unlock_hint: value.unlock_hint,
    }
}

fn root_mount(value: model::LinuxRootMount) -> wire::LinuxRootMount {
    wire::LinuxRootMount {
        fstab_partition_index: value.fstab_partition_index,
        source_spec: value.source_spec,
        evidence_path: value.evidence_path,
        evidence_line: value.evidence_line,
        status: value.status,
        resolved_partition_index: value.resolved_partition_index,
        filesystem_uuid: value.filesystem_uuid,
        gpt_partition_uuid: value.gpt_partition_uuid,
    }
}

fn derivation(value: model::DataSourceDerivation) -> wire::DataSourceDerivation {
    wire::DataSourceDerivation {
        relation_kind: value.relation_kind,
        parents: value
            .parents
            .into_iter()
            .map(|parent| wire::DataSourceDerivationParent {
                data_source_id: parent.data_source_id,
                name: parent.name,
                kind: parent.kind,
                revision: parent.revision,
            })
            .collect(),
        locator: value
            .locator
            .map(|locator| wire::DataSourceDerivationLocator {
                parent_data_source_id: locator.parent_data_source_id,
                parent_file_id: locator.parent_file_id,
                nested_file_path: locator.nested_file_path,
                offset: locator.offset,
                length: locator.length,
                probe_kind: locator.probe_kind,
            }),
    }
}

pub fn sources_response(result: Result<Vec<model::DataSourceSummary>, CommandError>) -> Vec<u8> {
    use wire::get_data_sources_response::Result;
    wire::GetDataSourcesResponse {
        result: Some(match result {
            Ok(items) => Result::Value(wire::DataSources {
                items: items.into_iter().map(source_summary).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn metrics_response(result: Result<model::CaseMetrics, CommandError>) -> Vec<u8> {
    use wire::get_case_metrics_response::Result;
    wire::GetCaseMetricsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::CaseMetrics {
                data_source_count: value.data_source_count,
                indexed_file_count: value.indexed_file_count,
                timeline_event_count: value.timeline_event_count,
                artifact_count: value.artifact_count,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn recent_response(result: Result<Vec<model::RecentObject>, CommandError>) -> Vec<u8> {
    use wire::get_recent_objects_response::Result;
    let result = result.and_then(|items| {
        items
            .into_iter()
            .map(|item| {
                Ok(wire::RecentObject {
                    id: item.id,
                    title: item.title,
                    detail: item.detail,
                    time: item.time,
                    kind: item.kind,
                    file_ref: item
                        .file_ref
                        .as_ref()
                        .map(crate::evidence_reference::to_proto)
                        .transpose()
                        .map_err(CommandError::from_service_error)?,
                })
            })
            .collect::<std::result::Result<Vec<_>, CommandError>>()
    });
    wire::GetRecentObjectsResponse {
        result: Some(match result {
            Ok(items) => Result::Value(wire::RecentObjects { items }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn rename_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::rename_data_source_response::Result;
    wire::RenameDataSourceResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::RenameDataSourceResult {}),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
