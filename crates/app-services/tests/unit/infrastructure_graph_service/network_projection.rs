use super::*;

fn projection() -> NetworkProjection {
    NetworkProjection {
        nodes: BTreeMap::new(),
        edges: Vec::new(),
        scopes: BTreeMap::new(),
        memberships: BTreeMap::new(),
    }
}

fn fact(source: &str, kind: &str, subject: &str, value: &str) -> Fact {
    Fact {
        id: format!("{source}:{kind}:{subject}:{value}"),
        data_source_id: source.into(),
        environment_object_id: format!("os:{source}"),
        evidence_ref: domain::evidence_lineage::EvidenceRef::file(
            domain::evidence_lineage::GenerationRef::new(
                domain::structure::SourceRevisionRef {
                    case_id: "case".into(),
                    source_id: source.into(),
                    revision: 1,
                },
                "catalog",
            )
            .unwrap(),
            domain::FileEntryId("network".into()),
        )
        .unwrap(),
        source_path: "/etc/network/interfaces".into(),
        line_number: 3,
        fact_kind: kind.into(),
        subject: subject.into(),
        value: value.into(),
        assertion_kind: "configured".into(),
        confidence: "candidate".into(),
        parser: "linux.network.config.v1".into(),
    }
}

#[test]
fn ipv6_links_keep_shared_cluster_scope_and_preserve_configuration_evidence() {
    let mut graph = projection();
    graph
        .memberships
        .insert("a".into(), BTreeSet::from(["cluster".into()]));
    graph
        .memberships
        .insert("b".into(), BTreeSet::from(["cluster".into()]));
    let facts = vec![
        fact("a", "cluster_link", "node-b", "ring0_addr:2001:db8::2"),
        fact("b", "interface_address", "ens33", "2001:db8::2/64"),
    ];
    for source in ["a", "b"] {
        graph.node(
            &format!("os:{source}"),
            "environment",
            "os_instance",
            source,
            source,
            None,
        );
    }
    for fact in &facts {
        graph.project_fact(fact);
    }
    let mut diagnostics = Vec::new();
    crate::infrastructure_graph_service::network_relations::append(
        &mut graph,
        &facts,
        &mut diagnostics,
    );
    let edge = graph
        .edges
        .iter()
        .find(|edge| edge.relation_kind == "configured_link")
        .unwrap();
    assert_eq!(edge.target_id, "os:b");
    assert_eq!(edge.evidence[0].assertion_kind, "configured");
    assert_eq!(edge.evidence[0].line_number, Some(3));
    assert!(diagnostics.is_empty());
}

#[test]
fn duplicate_addresses_do_not_invent_links_between_independent_scopes() {
    let mut graph = projection();
    let facts = vec![
        fact("a", "cluster_link", "node-b", "ring0_addr:192.0.2.2"),
        fact("b", "interface_address", "ens33", "192.0.2.2/24"),
    ];
    for fact in &facts {
        graph.project_fact(fact);
    }
    crate::infrastructure_graph_service::network_relations::append(
        &mut graph,
        &facts,
        &mut Vec::new(),
    );
    assert!(!graph
        .edges
        .iter()
        .any(|edge| edge.source_id == "os:a" && edge.target_id == "os:b"));
    assert!(graph
        .nodes
        .values()
        .any(|node| node.kind == "ip_address" && node.status == "missing"));
}

#[test]
fn endpoint_slice_targets_its_own_namespace_and_preserves_the_file_reference() {
    let mut graph = projection();
    graph.scopes.insert("a".into(), vec!["cluster".into()]);
    let facts = vec![
        fact(
            "a",
            "kubernetes_service",
            "default/web",
            "cluster_ip=10.0.0.1",
        ),
        fact(
            "a",
            "kubernetes_endpoint_slice",
            "default/web-1",
            "service=web",
        ),
    ];
    for fact in &facts {
        graph.project_fact(fact);
    }
    crate::infrastructure_graph_service::network_relations::append(
        &mut graph,
        &facts,
        &mut Vec::new(),
    );
    let edge = graph
        .edges
        .iter()
        .find(|edge| edge.relation_kind == "backs")
        .unwrap();
    assert_eq!(
        edge.target_id,
        key("cluster", "kubernetes_service", "default/web")
    );
    assert_eq!(
        edge.evidence[0]
            .evidence_ref
            .as_ref()
            .and_then(|value| value.local_id()),
        Some("network")
    );
}

#[test]
fn cni_networks_keep_config_file_identity_and_attach_configured_subnets() {
    let mut graph = projection();
    let mut facts = vec![
        fact("a", "cni_network", "plugin", "bridge"),
        fact("a", "cni_network", "name", "pod-network"),
        fact("a", "cni_network", "subnet", "10.42.0.0/16"),
        fact("a", "cni_network", "name", "management"),
    ];
    facts[3].evidence_ref = domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: "case".into(),
                source_id: "a".into(),
                revision: 1,
            },
            "catalog",
        )
        .unwrap(),
        domain::FileEntryId("management-network".into()),
    )
    .unwrap();
    for fact in &facts {
        graph.project_fact(fact);
    }
    let networks = graph
        .nodes
        .values()
        .filter(|node| node.kind == "cni_network")
        .collect::<Vec<_>>();
    assert_eq!(networks.len(), 2);
    let pod = networks
        .iter()
        .find(|node| node.name == "pod-network")
        .unwrap();
    assert_eq!(
        pod.evidence[0]
            .evidence_ref
            .as_ref()
            .and_then(|value| value.local_id()),
        Some("network")
    );
    assert!(graph.edges.iter().any(|edge| {
        edge.source_id == pod.id
            && graph.nodes[&edge.target_id].name == "10.42.0.0/16"
            && edge.relation_kind == "contains"
    }));
}

#[test]
fn duplicate_configured_owners_show_conflict_without_selecting_a_host() {
    let mut graph = projection();
    for source in ["a", "b", "c"] {
        graph
            .memberships
            .insert(source.into(), BTreeSet::from(["cluster".into()]));
    }
    let facts = vec![
        fact("a", "gateway", "ens33", "192.0.2.2"),
        fact("b", "interface_address", "ens33", "192.0.2.2/24"),
        fact("c", "interface_address", "ens33", "192.0.2.2/24"),
    ];
    for fact in &facts {
        graph.project_fact(fact);
    }
    let mut diagnostics = Vec::new();
    crate::infrastructure_graph_service::network_relations::append(
        &mut graph,
        &facts,
        &mut diagnostics,
    );
    let route = graph
        .edges
        .iter()
        .find(|edge| edge.relation_kind == "routes_to")
        .unwrap();
    assert_eq!(graph.nodes[&route.target_id].status, "conflict");
    assert!(!route.target_id.starts_with("os:"));
    assert_eq!(diagnostics.len(), 1);
}

#[test]
fn loopback_and_link_local_network_noise_is_omitted_from_projection() {
    let mut graph = projection();
    let facts = vec![
        fact("a", "interface_address", "lo", "127.0.0.1/8"),
        fact("a", "interface_address", "ens33", "127.0.0.1/8"),
        fact("a", "interface_address", "ens33", "::1/128"),
        fact("a", "interface_address", "ens33", "fe80::1/64"),
        fact("a", "interface_address", "ens33", "169.254.1.2/16"),
        fact("a", "interface_address", "ens33", "192.0.2.10/24"),
        fact("a", "gateway", "ens33", "127.0.0.1"),
        fact("a", "bridge_member", "vmbr0", "lo"),
    ];
    for fact in &facts {
        graph.project_fact(fact);
    }
    crate::infrastructure_graph_service::network_relations::append(
        &mut graph,
        &facts,
        &mut Vec::new(),
    );
    assert!(!graph.nodes.values().any(|node| node.name == "lo"));
    assert!(graph
        .nodes
        .values()
        .any(|node| node.kind == "network_interface" && node.name == "ens33"));
    let addresses = graph
        .nodes
        .values()
        .filter(|node| node.kind == "ip_address")
        .map(|node| node.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(addresses, vec!["192.0.2.10/24"]);
}
