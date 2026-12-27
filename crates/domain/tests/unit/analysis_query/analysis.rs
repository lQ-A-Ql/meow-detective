use super::*;

#[test]
fn system_info_serializes_camel_case_and_status() {
    let dto = AnalysisSystemInfoDto {
        result: None,
        computer_name: Some("host".to_string()),
        os_version: None,
        build_number: None,
        install_date: None,
        registered_owner: None,
        organization: None,
        product_id: None,
        network_adapters: vec![AnalysisNetworkAdapterDto {
            name: "Ethernet".to_string(),
            mac_address: Some("00:11:22:33:44:55".to_string()),
            ip_addresses: vec!["192.0.2.10".to_string()],
            dhcp_enabled: Some(true),
            dhcp_server: None,
        }],
        boot_history: vec![AnalysisBootRecordDto {
            timestamp: "2026-01-01T00:00:00Z".to_string(),
            boot_type: "eventLogStarted".to_string(),
            source: "Windows/System32/winevt/Logs/System.evtx".to_string(),
            event_id: Some(6005),
            record_id: Some(42),
            note: Some("EventLog 6005 candidate, not a direct boot assertion".to_string()),
            details: std::collections::BTreeMap::new(),
            provenance: AnalysisProvenanceDto {
                data_source_id: "ds-1".to_string(),
                artifact_path: "Windows/System32/winevt/Logs/System.evtx".to_string(),
                parser: "evtx.boot_shutdown".to_string(),
                parsed_at: "2026-01-01T00:00:00+00:00".to_string(),
                status: AnalysisParseStatusDto::Parsed,
                warnings: Vec::new(),
            },
        }],
        timezone: None,
        shutdown_time: Some("2026-01-01T01:00:00Z".to_string()),
        language: None,
        status: AnalysisParseStatusDto::NotParsed,
        warnings: vec!["parser unavailable".to_string()],
        provenance: vec![AnalysisProvenanceDto {
            data_source_id: "ds-1".to_string(),
            artifact_path: "Windows/System32/config/SYSTEM".to_string(),
            parser: "registry.system".to_string(),
            parsed_at: "2026-01-01T00:00:00+00:00".to_string(),
            status: AnalysisParseStatusDto::NotParsed,
            warnings: vec!["value traversal unavailable".to_string()],
        }],
        field_provenance: vec![AnalysisFieldProvenanceDto {
            field: "computerName".to_string(),
            value_name: "ComputerName".to_string(),
            key_path: "ControlSet001\\Control\\ComputerName\\ComputerName".to_string(),
            hive_path: "Windows/System32/config/SYSTEM".to_string(),
            parser: "registry.system".to_string(),
        }],
    };

    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["computerName"], "host");
    assert_eq!(json["shutdownTime"], "2026-01-01T01:00:00Z");
    assert_eq!(
        json["networkAdapters"][0]["macAddress"],
        "00:11:22:33:44:55"
    );
    assert_eq!(json["bootHistory"][0]["bootType"], "eventLogStarted");
    assert_eq!(json["bootHistory"][0]["eventId"], 6005);
    assert_eq!(json["bootHistory"][0]["recordId"], 42);
    assert_eq!(
        json["bootHistory"][0]["note"],
        "EventLog 6005 candidate, not a direct boot assertion"
    );
    assert_eq!(json["status"], "notParsed");
    assert_eq!(json["provenance"][0]["dataSourceId"], "ds-1");
    assert_eq!(
        json["provenance"][0]["artifactPath"],
        "Windows/System32/config/SYSTEM"
    );
    assert_eq!(
        json["provenance"][0]["parsedAt"],
        "2026-01-01T00:00:00+00:00"
    );
    assert_eq!(json["fieldProvenance"][0]["field"], "computerName");
    assert_eq!(json["fieldProvenance"][0]["valueName"], "ComputerName");
    assert!(json.get("computer_name").is_none());
}

#[test]
fn provenance_serializes_required_camel_case_fields() {
    let dto = AnalysisProvenanceDto {
        data_source_id: "ds".to_string(),
        artifact_path: "Windows/System32/winevt/Logs/System.evtx".to_string(),
        parser: "evtx.boot_shutdown".to_string(),
        parsed_at: "2026-01-01T00:00:00+00:00".to_string(),
        status: AnalysisParseStatusDto::Unavailable,
        warnings: vec!["EVTX parser is unavailable".to_string()],
    };

    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["dataSourceId"], "ds");
    assert_eq!(
        json["artifactPath"],
        "Windows/System32/winevt/Logs/System.evtx"
    );
    assert_eq!(json["parser"], "evtx.boot_shutdown");
    assert_eq!(json["parsedAt"], "2026-01-01T00:00:00+00:00");
    assert_eq!(json["status"], "unavailable");
    assert_eq!(json["warnings"][0], "EVTX parser is unavailable");
    assert!(json.get("data_source_id").is_none());
}

#[test]
fn registry_network_adapter_serializes_complete_tcpip_contract() {
    let dto = RegistryNetworkAdapterDto {
        guid: "{ADAPTER-GUID}".to_string(),
        name: "Ethernet".to_string(),
        description: Some("Intel Ethernet Controller".to_string()),
        mac_address: Some("00:11:22:33:44:55".to_string()),
        permanent_mac_address: Some("00:11:22:33:44:56".to_string()),
        ip_addresses: vec!["192.0.2.10".to_string()],
        subnet_masks: vec!["255.255.255.0".to_string()],
        gateways: vec!["192.0.2.1".to_string()],
        dhcp_enabled: Some(true),
        dhcp_server: Some("192.0.2.2".to_string()),
        dns_servers: vec!["192.0.2.53".to_string()],
        pnp_instance_id: Some("PCI\\VEN_8086&DEV_1234".to_string()),
        service_name: Some("e1dexpress".to_string()),
    };

    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["ipAddresses"][0], "192.0.2.10");
    assert_eq!(json["subnetMasks"][0], "255.255.255.0");
    assert_eq!(json["permanentMacAddress"], "00:11:22:33:44:56");
    assert_eq!(json["pnpInstanceId"], "PCI\\VEN_8086&DEV_1234");
    assert!(json.get("ip_addresses").is_none());
}

#[test]
fn current_provenance_contract_is_bounded_to_source_attribution() {
    let dto = EvidenceCategoryDto {
        category: "ProgramExecution".to_string(),
        display_name: "Program execution".to_string(),
        status: AnalysisParseStatusDto::Parsed,
        file_count: 1,
        total_size: 98_304,
        artifact_count: 2,
        confidence: 0.95,
        sources: vec![EvidenceSourceDto {
            file_id: "file-prefetch".to_string(),
            path: "Windows/Prefetch/CMD.EXE-12345678.pf".to_string(),
            size: 98_304,
            evidence_kind: "execution_artifact".to_string(),
            parser: "prefetch".to_string(),
            status: AnalysisParseStatusDto::Parsed,
            artifact_count: 2,
            warnings: Vec::new(),
        }],
        warnings: Vec::new(),
        provenance: vec![AnalysisProvenanceDto {
            data_source_id: "ds-001".to_string(),
            artifact_path: "Windows/Prefetch/CMD.EXE-12345678.pf".to_string(),
            parser: "prefetch".to_string(),
            parsed_at: "2026-01-01T00:00:00+00:00".to_string(),
            status: AnalysisParseStatusDto::Parsed,
            warnings: Vec::new(),
        }],
    };

    let json = serde_json::to_value(dto).unwrap();
    assert!((json["confidence"].as_f64().unwrap() - 0.95).abs() < 0.000_001);
    assert_eq!(json["sources"][0]["fileId"], "file-prefetch");
    assert_eq!(json["sources"][0]["evidenceKind"], "execution_artifact");
    assert_eq!(json["sources"][0]["parser"], "prefetch");
    assert_eq!(json["provenance"][0]["dataSourceId"], "ds-001");
    assert_eq!(
        json["provenance"][0]["artifactPath"],
        "Windows/Prefetch/CMD.EXE-12345678.pf"
    );
    assert_eq!(json["provenance"][0]["parser"], "prefetch");
    assert!(json["sources"][0].get("file_id").is_none());
    assert!(json["provenance"][0].get("data_source_id").is_none());
    assert!(json["provenance"][0].get("sourceHash").is_none());
    assert!(json["provenance"][0].get("parserVersion").is_none());
}

#[test]
fn classification_serializes_camel_case() {
    let dto = AnalysisFileClassificationDto {
        category: "Documents".to_string(),
        files: vec![AnalysisClassifiedFileDto {
            file_id: "file-1".to_string(),
            path: "doc.pdf".to_string(),
            name: "doc.pdf".to_string(),
            size: 4,
            file_type: "PDF".to_string(),
            magic_description: "PDF Document".to_string(),
            provenance: AnalysisProvenanceDto {
                data_source_id: "ds-1".to_string(),
                artifact_path: "doc.pdf".to_string(),
                parser: "analysis.magic".to_string(),
                parsed_at: "2026-01-01T00:00:00+00:00".to_string(),
                status: AnalysisParseStatusDto::Parsed,
                warnings: Vec::new(),
            },
        }],
        file_count: 1,
        total_size: 4,
        status: AnalysisParseStatusDto::Parsed,
        warnings: Vec::new(),
        provenance: vec![AnalysisProvenanceDto {
            data_source_id: "ds-1".to_string(),
            artifact_path: "doc.pdf".to_string(),
            parser: "analysis.magic".to_string(),
            parsed_at: "2026-01-01T00:00:00+00:00".to_string(),
            status: AnalysisParseStatusDto::Parsed,
            warnings: Vec::new(),
        }],
    };

    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["files"][0]["fileId"], "file-1");
    assert_eq!(json["fileCount"], 1);
    assert_eq!(json["totalSize"], 4);
    assert_eq!(json["files"][0]["fileType"], "PDF");
    assert_eq!(json["files"][0]["magicDescription"], "PDF Document");
    assert_eq!(json["files"][0]["provenance"]["dataSourceId"], "ds-1");
    assert_eq!(json["provenance"][0]["artifactPath"], "doc.pdf");
}
