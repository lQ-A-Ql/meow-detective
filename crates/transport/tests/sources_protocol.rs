use domain::{
    source_query as model,
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionRef},
};
use prost::Message;
use transport::{proto::meow::sources::v1 as wire, sources};

#[test]
fn source_summary_preserves_capture_catalog_and_uint64_values() {
    let revision = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    let input = model::DataSourceSummary {
        id: "source".into(),
        name: "Evidence".into(),
        kind: "raw".into(),
        source_path: "C:/evidence.raw".into(),
        imported_at: "2026-12-07T12:00:00Z".into(),
        file_count: Some(u64::MAX),
        storage_model: Some("source_db".into()),
        source_db_rel_path: None,
        index_rel_path: None,
        staging_rel_path: None,
        platform: "windows".into(),
        profile: None,
        import_state: Some("ready".into()),
        schema_version: None,
        last_error: None,
        structure_run: None,
        catalog_version: Some("manifest".into()),
        source_hash: None,
        hash_status: None,
        original_disk_sha256: None,
        original_disk_hash_status: None,
        canonical_path: None,
        evidence_size: Some(u64::MAX),
        reader_kind: Some("raw".into()),
        provenance_status: None,
        warnings: vec![],
        partitions: vec![model::DataSourcePartition {
            index: 1,
            name: "Partition".into(),
            kind_label: "NTFS".into(),
            status: "supported".into(),
            offset: 9_007_199_254_740_993,
            length: u64::MAX,
            type_guid: None,
            gpt_partition_uuid: None,
            filesystem_uuid: None,
            filesystem: Some("NTFS".into()),
            unlock_hint: None,
        }],
        gpt_disk_guid: None,
        linux_root_mounts: vec![],
        derivation: Some(model::DataSourceDerivation {
            relation_kind: "nested_range".into(),
            parents: vec![model::DataSourceDerivationParent {
                data_source_id: "parent".into(),
                name: "Parent".into(),
                kind: "e01".into(),
                revision: u64::MAX - 1,
            }],
            locator: None,
        }),
        capture: Some(
            SourceCaptureRef::new(revision.clone(), AcquisitionId("acquisition".into())).unwrap(),
        ),
        catalog_generation: Some("catalog-generation".into()),
    };
    let response =
        wire::GetDataSourcesResponse::decode(sources::sources_response(Ok(vec![input])).as_slice())
            .unwrap();
    let Some(wire::get_data_sources_response::Result::Value(value)) = response.result else {
        panic!("sources are required");
    };
    let source = &value.items[0];
    assert_eq!(
        source
            .capture
            .as_ref()
            .unwrap()
            .source
            .as_ref()
            .unwrap()
            .revision,
        revision.revision
    );
    assert_eq!(
        source.capture.as_ref().unwrap().acquisition_id,
        "acquisition"
    );
    assert_eq!(
        source.catalog_generation.as_deref(),
        Some("catalog-generation")
    );
    assert_eq!(source.partitions[0].offset, 9_007_199_254_740_993);
    assert_eq!(
        source.derivation.as_ref().unwrap().parents[0].revision,
        u64::MAX - 1
    );
    let json =
        transport::proto_json::to_value("meow.sources.v1.DataSourceSummary", source).unwrap();
    assert_eq!(json["fileCount"], u64::MAX.to_string());
    assert_eq!(json["partitions"][0]["offset"], "9007199254740993");
    assert_eq!(json["capture"]["source"]["revision"], u64::MAX.to_string());
}

#[test]
fn case_metrics_binary_preserves_large_counts_and_error_results() {
    let encoded = sources::metrics_response(Ok(model::CaseMetrics {
        indexed_file_count: u64::MAX,
        ..Default::default()
    }));
    let value = wire::GetCaseMetricsResponse::decode(encoded.as_slice()).unwrap();
    assert!(
        matches!(value.result, Some(wire::get_case_metrics_response::Result::Value(value)) if value.indexed_file_count == u64::MAX)
    );
    let failed = wire::GetDataSourcesResponse::decode(
        sources::sources_response(Err(transport::CommandError::conflict("source changed")))
            .as_slice(),
    )
    .unwrap();
    assert!(
        matches!(failed.result, Some(wire::get_data_sources_response::Result::Error(error)) if error.message == "source changed")
    );
}
