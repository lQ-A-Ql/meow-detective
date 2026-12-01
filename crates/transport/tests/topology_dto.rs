use transport::dto::{
    AnalysisObjectKindDto, EnvironmentObjectKindDto, InfrastructureRelationKindDto,
    StorageObjectKindDto, TopologyEdgeKindDto, TopologyMemberRoleDto, TopologyScopeKindDto,
};

#[test]
fn topology_contract_uses_stable_snake_case_values() {
    assert_eq!(
        serde_json::to_string(&TopologyScopeKindDto::Kubernetes).unwrap(),
        "\"kubernetes\""
    );
    assert_eq!(
        serde_json::to_string(&TopologyMemberRoleDto::StorageNode).unwrap(),
        "\"storage_node\""
    );
    assert_eq!(
        serde_json::to_string(&TopologyEdgeKindDto::ProvidesStorage).unwrap(),
        "\"provides_storage\""
    );
    assert_eq!(
        serde_json::to_string(&EnvironmentObjectKindDto::VirtualMachine).unwrap(),
        "\"virtual_machine\""
    );
    assert_eq!(
        serde_json::to_string(&StorageObjectKindDto::CephRbd).unwrap(),
        "\"ceph_rbd\""
    );
    assert_eq!(
        serde_json::to_string(&AnalysisObjectKindDto::Artifact).unwrap(),
        "\"artifact\""
    );
    assert_eq!(
        serde_json::to_string(&InfrastructureRelationKindDto::MaterializesAs).unwrap(),
        "\"materializes_as\""
    );
}

#[test]
fn graph_evidence_and_emulation_media_preserve_source_ownership_in_camel_case() {
    let evidence = transport::dto::InfrastructureEvidenceDto {
        data_source_id: "source".into(),
        file_id: Some("file".into()),
        source_path: Some("/etc/network/interfaces".into()),
        line_number: Some(12),
        parser: "linux.network.config.v1".into(),
        assertion_kind: "configured".into(),
    };
    let value = serde_json::to_value(&evidence).unwrap();
    assert_eq!(value["dataSourceId"], "source");
    assert_eq!(value["lineNumber"], 12);
    assert_eq!(
        serde_json::from_value::<transport::dto::InfrastructureEvidenceDto>(value).unwrap(),
        evidence
    );
    let plan = transport::dto::EmulationMediaPlanDto {
        media: vec![transport::dto::EmulationMediaDto {
            data_source_id: "source".into(),
            name: "Boot disk".into(),
            kind: "raw".into(),
            source_revision: 2,
            logical_bytes: 1048576,
        }],
        boot_data_source_id: Some("source".into()),
        firmware: "bios".into(),
        blockers: Vec::new(),
    };
    let value = serde_json::to_value(&plan).unwrap();
    assert_eq!(value["bootDataSourceId"], "source");
    assert_eq!(value["media"][0]["sourceRevision"], 2);
    assert_eq!(
        serde_json::from_value::<transport::dto::EmulationMediaPlanDto>(value).unwrap(),
        plan
    );
}
