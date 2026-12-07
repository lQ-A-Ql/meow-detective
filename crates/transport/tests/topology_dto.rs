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
fn emulation_media_preserves_source_ownership_in_camel_case() {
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
