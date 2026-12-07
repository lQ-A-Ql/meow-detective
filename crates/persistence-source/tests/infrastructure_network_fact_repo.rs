use persistence_source::repositories::infrastructure_network_fact_repo::{
    InfrastructureNetworkFactRecord, InfrastructureNetworkFactRepo,
};
use persistence_sqlite::{
    open_in_memory,
    repositories::environment_object_repo::{EnvironmentObjectRecord, EnvironmentObjectRepo},
    runner,
};

fn fact(id: &str, kind: &str) -> InfrastructureNetworkFactRecord {
    InfrastructureNetworkFactRecord {
        id: id.to_string(),
        case_id: "case-network".to_string(),
        data_source_id: "source-network".to_string(),
        environment_object_id: "source:source-network@1".to_string(),
        file_id: "file-network".to_string(),
        evidence_ref: domain::evidence_lineage::EvidenceRef::file(
            domain::evidence_lineage::GenerationRef::new(
                domain::structure::SourceRevisionRef {
                    case_id: "case-network".into(),
                    source_id: "source-network".into(),
                    revision: 1,
                },
                "catalog-generation",
            )
            .unwrap(),
            domain::FileEntryId("file-network".into()),
        )
        .unwrap(),
        source_path: "/etc/pve/.version".to_string(),
        line_number: 1,
        fact_kind: kind.to_string(),
        subject: "pve".to_string(),
        value: "pve-manager/8.2-1".to_string(),
        assertion_kind: "configured".to_string(),
        confidence: "candidate".to_string(),
        parser: "test".to_string(),
        source_artifact_id: "artifact-network".to_string(),
    }
}

#[test]
fn replacement_deduplicates_exact_facts_and_accepts_platform_kinds() {
    let conn = open_in_memory().unwrap();
    runner::run_all(&conn).unwrap();
    conn.execute(
        "INSERT INTO cases (id, name) VALUES ('case-network', 'network')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO data_sources (id, case_id, name, kind, source_path) VALUES ('source-network', 'case-network', 'source', 'e01', 'source.E01')",
        [],
    )
    .unwrap();
    EnvironmentObjectRepo::new(&conn)
        .insert_if_absent(&EnvironmentObjectRecord {
            id: "source:source-network@1".to_string(),
            case_id: "case-network".to_string(),
            object_kind: "os_instance".to_string(),
            name: "host".to_string(),
            identity_state: "candidate".to_string(),
            status: "ready".to_string(),
            provenance_json: r#"{"dataSourceId":"source-network","sourceRevision":{"revision":1}}"#
                .to_string(),
        })
        .unwrap();
    let revisions =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&conn);
    let content = domain::structure::SourceRevisionContent::observed(
        domain::structure::AcquisitionId("network-acquisition".into()),
        0,
        None,
    );
    revisions
        .bind("case-network", "source-network", &content, true)
        .unwrap();
    let repo = InfrastructureNetworkFactRepo::new(&conn);
    let first = fact("fact-1", "platform_version");
    let duplicate = fact("fact-2", "platform_version");
    repo.replace_for_source("case-network", "source-network", &[first, duplicate])
        .unwrap();
    let facts = repo.list_for_case("case-network").unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].id, "fact-1");
    assert_eq!(
        facts[0].evidence_ref,
        fact("fact-1", "platform_version").evidence_ref
    );
    let mut wrong_reference = facts[0].clone();
    wrong_reference.file_id = "another-file".into();
    assert!(repo
        .replace_for_source("case-network", "source-network", &[wrong_reference])
        .is_err());
    let mut outside = fact("outside", "platform_version");
    outside.data_source_id = "another-source".into();
    assert!(repo
        .replace_for_source(
            "case-network",
            "source-network",
            &[facts[0].clone(), outside],
        )
        .is_err());
    assert_eq!(repo.list_for_case("case-network").unwrap(), facts);
    let mut changed = content;
    changed.metadata_identity = Some("changed-network-source".into());
    changed.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    revisions
        .bind("case-network", "source-network", &changed, true)
        .unwrap();
    assert!(repo.list_for_case("case-network").unwrap().is_empty());
}
