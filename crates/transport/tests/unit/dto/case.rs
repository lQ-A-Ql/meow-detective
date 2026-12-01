use super::*;

#[test]
fn derived_ntfs_disk_provenance_round_trip_distinguishes_source_and_guest() {
    let dto = crate::dto::case::DerivedNtfsDiskDto {
        layout_version: 1,
        source_media_bytes: 2_000_396_321_280,
        source_volume_offset: 0,
        source_volume_bytes: 275_402_194_944,
        source_volume_serial: "4482D035A65A1162".into(),
        guest_partition_index: 1,
        guest_partition_offset: 1_048_576,
        guest_disk_bytes: 275_403_243_520,
        generated_disk_signature: 123,
        source_hidden_sectors: 649216,
        guest_hidden_sectors: 2048,
        generated_mbr_sha256: "aa".repeat(32),
        boot_repair_required: true,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["sourceVolumeOffset"], 0);
    assert_eq!(json["guestPartitionOffset"], 1048576);
    assert_eq!(
        serde_json::from_value::<crate::dto::case::DerivedNtfsDiskDto>(json).unwrap(),
        dto
    );
}

#[test]
fn direct_ntfs_geometry_round_trips_without_a_fabricated_partition_uuid() {
    let dto = crate::dto::DirectNtfsVolumeDto {
        bytes_per_sector: 512,
        logical_media_bytes: 2_000_396_321_280,
        declared_volume_bytes: 275_402_194_432,
        verified_extent_bytes: Some(275_402_194_944),
        volume_serial: "4482D035A65A1162".into(),
    };
    let value = serde_json::to_value(&dto).unwrap();
    assert_eq!(value["volumeSerial"], "4482D035A65A1162");
    assert!(value.get("uuid").is_none());
    assert_eq!(
        serde_json::from_value::<crate::dto::DirectNtfsVolumeDto>(value).unwrap(),
        dto
    );
    let absent = crate::dto::DirectNtfsVolumeDto {
        verified_extent_bytes: None,
        ..dto
    };
    assert!(serde_json::to_value(absent)
        .unwrap()
        .get("verifiedExtentBytes")
        .is_none());
}

#[test]
fn data_source_summary_serializes_provenance_fields_as_frontend_contract() {
    let dto = DataSourceSummaryDto {
        gpt_disk_guid: Some("12345678-9abc-def0-1122-334455667788".into()),
        linux_root_mounts: Vec::new(),
        derivation: Some(crate::dto::DataSourceDerivationDto {
            relation_kind: "lvm_logical_volume".into(),
            parents: vec![crate::dto::DataSourceDerivationParentDto {
                data_source_id: "parent-1".into(),
                name: "Evidence Disk".into(),
                kind: "raw".into(),
                revision: 3,
            }],
            locator: Some(crate::dto::DataSourceDerivationLocatorDto {
                parent_data_source_id: "parent-1".into(),
                parent_file_id: Some("file-1".into()),
                nested_file_path: "disk.vhd".into(),
                offset: 0,
                length: 4096,
                probe_kind: "vhd-fixed-range".into(),
            }),
        }),
        id: "ds-1".to_string(),
        name: "Evidence".to_string(),
        kind: "raw".to_string(),
        source_path: "D:/evidence/disk.raw".to_string(),
        imported_at: "2026-06-04T00:00:00Z".to_string(),
        file_count: Some(42),
        storage_model: Some("source_db".to_string()),
        source_db_rel_path: Some("sources/ds-1/source.db".to_string()),
        index_rel_path: Some("sources/ds-1/index".to_string()),
        staging_rel_path: Some("staging/ds-1".to_string()),
        platform: "windows".to_string(),
        profile: Some("triage".to_string()),
        import_state: Some("ready".to_string()),
        schema_version: Some("source_002_data_source_metadata".to_string()),
        last_error: None,
        processing: Some(DataSourceProcessingSummaryDto {
            state: "ready".to_string(),
            total_count: 6,
            ready_count: 6,
            pending_count: 0,
            running_count: 0,
            failed_count: 0,
            deferred_count: 0,
            last_error: None,
            phases: vec![DataSourceProcessingPhaseDto {
                phase: "catalog".to_string(),
                state: "ready".to_string(),
                version: 2,
                stats: serde_json::json!({"recordCount": 42}),
                last_error: None,
                started_at: Some("2026-07-17 00:00:00".to_string()),
                completed_at: Some("2026-07-17 00:00:01".to_string()),
                heartbeat_at: Some("2026-07-17 00:00:01".to_string()),
                lease_expires_at: None,
                updated_at: "2026-07-17 00:00:01".to_string(),
            }],
        }),
        source_hash: Some("a".repeat(64)),
        hash_status: Some("hashed".to_string()),
        original_disk_sha256: Some("b".repeat(64)),
        original_disk_hash_status: Some("ready".to_string()),
        canonical_path: Some("D:/canonical/disk.raw".to_string()),
        evidence_size: Some(4096),
        reader_kind: Some("raw".to_string()),
        provenance_status: Some("recorded".to_string()),
        warnings: vec!["metadata warning".to_string()],
        partitions: vec![DataSourcePartitionDto {
            index: 1,
            name: "Basic data".to_string(),
            kind_label: "NTFS".to_string(),
            status: "supported".to_string(),
            offset: 1048576,
            length: 4096,
            type_guid: None,
            gpt_partition_uuid: Some("00112233-4455-6677-8899-aabbccddeeff".into()),
            filesystem_uuid: Some("11112222-3333-4444-5555-666677778888".into()),
            filesystem: Some("NTFS".to_string()),
            unlock_hint: None,
        }],
    };

    let value = serde_json::to_value(dto).unwrap();

    assert_eq!(
        value["partitions"][0]["gptPartitionUuid"],
        "00112233-4455-6677-8899-aabbccddeeff"
    );
    assert_eq!(value["sourcePath"], "D:/evidence/disk.raw");
    assert_eq!(value["gptDiskGuid"], "12345678-9abc-def0-1122-334455667788");
    assert_eq!(value["importedAt"], "2026-06-04T00:00:00Z");
    assert_eq!(value["fileCount"], 42);
    assert_eq!(value["storageModel"], "source_db");
    assert_eq!(value["sourceDbRelPath"], "sources/ds-1/source.db");
    assert_eq!(value["indexRelPath"], "sources/ds-1/index");
    assert_eq!(value["stagingRelPath"], "staging/ds-1");
    assert_eq!(value["platform"], "windows");
    assert_eq!(value["profile"], "triage");
    assert_eq!(value["importState"], "ready");
    assert_eq!(value["schemaVersion"], "source_002_data_source_metadata");
    assert_eq!(value["processing"]["state"], "ready");
    assert_eq!(value["processing"]["readyCount"], 6);
    assert_eq!(value["processing"]["phases"][0]["phase"], "catalog");
    assert_eq!(value["processing"]["phases"][0]["version"], 2);
    assert_eq!(value["processing"]["phases"][0]["stats"]["recordCount"], 42);
    assert_eq!(value["sourceHash"], "a".repeat(64));
    assert_eq!(value["hashStatus"], "hashed");
    assert_eq!(value["canonicalPath"], "D:/canonical/disk.raw");
    assert_eq!(value["evidenceSize"], 4096);
    assert_eq!(value["readerKind"], "raw");
    assert_eq!(value["provenanceStatus"], "recorded");
    assert_eq!(value["warnings"][0], "metadata warning");
    assert_eq!(value["partitions"][0]["kindLabel"], "NTFS");
    assert_eq!(value["derivation"]["relationKind"], "lvm_logical_volume");
    assert_eq!(
        value["derivation"]["parents"][0]["dataSourceId"],
        "parent-1"
    );
    assert_eq!(value["derivation"]["locator"]["nestedFilePath"], "disk.vhd");
    assert!(value.get("source_hash_sha256").is_none());
    assert!(value.get("source_hash").is_none());
    assert!(value.get("canonical_source_path").is_none());
    assert!(value.get("canonical_path").is_none());
}

#[test]
fn data_source_summary_skips_missing_optional_provenance_fields() {
    let dto = DataSourceSummaryDto {
        gpt_disk_guid: None,
        linux_root_mounts: Vec::new(),
        derivation: None,
        id: "ds-legacy".to_string(),
        name: "Legacy".to_string(),
        kind: "raw".to_string(),
        source_path: "D:/legacy.raw".to_string(),
        imported_at: "2026-06-04T00:00:00Z".to_string(),
        file_count: None,
        storage_model: None,
        source_db_rel_path: None,
        index_rel_path: None,
        staging_rel_path: None,
        platform: "linux".to_string(),
        profile: None,
        import_state: None,
        schema_version: None,
        last_error: None,
        processing: None,
        source_hash: None,
        hash_status: None,
        original_disk_sha256: None,
        original_disk_hash_status: None,
        canonical_path: None,
        evidence_size: None,
        reader_kind: None,
        provenance_status: None,
        warnings: Vec::new(),
        partitions: Vec::new(),
    };

    let value = serde_json::to_value(dto).unwrap();

    assert!(value.get("fileCount").is_none());
    assert!(value.get("storageModel").is_none());
    assert!(value.get("sourceDbRelPath").is_none());
    assert!(value.get("indexRelPath").is_none());
    assert!(value.get("stagingRelPath").is_none());
    assert_eq!(value["platform"], "linux");
    assert!(value.get("profile").is_none());
    assert!(value.get("importState").is_none());
    assert!(value.get("schemaVersion").is_none());
    assert!(value.get("lastError").is_none());
    assert!(value.get("processing").is_none());
    assert!(value.get("sourceHash").is_none());
    assert!(value.get("hashStatus").is_none());
    assert!(value.get("canonicalPath").is_none());
    assert!(value.get("evidenceSize").is_none());
    assert!(value.get("readerKind").is_none());
    assert!(value.get("provenanceStatus").is_none());
    assert!(value.get("warnings").is_none());
    assert!(value.get("partitions").is_none());
    assert!(value.get("derivation").is_none());
}

#[test]
fn partition_identity_fields_are_optional_for_ipc_payloads() {
    let partition: DataSourcePartitionDto = serde_json::from_value(serde_json::json!({
        "index": 1, "name": "Data", "kindLabel": "NTFS", "status": "supported",
        "offset": 4096, "length": 1024
    }))
    .unwrap();
    assert!(partition.gpt_partition_uuid.is_none());
    assert!(partition.filesystem_uuid.is_none());
    assert!(serde_json::to_value(partition)
        .unwrap()
        .get("gptPartitionUuid")
        .is_none());
}
