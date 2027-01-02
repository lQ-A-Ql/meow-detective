use super::network_projection::{key, NetworkProjection};
use domain::infrastructure_graph::InfrastructureNetworkFact as Fact;
use std::{collections::BTreeMap, net::IpAddr};

pub(super) fn append(graph: &mut NetworkProjection, facts: &[Fact], diagnostics: &mut Vec<String>) {
    let mut owners = BTreeMap::<IpAddr, Vec<&Fact>>::new();
    for fact in facts
        .iter()
        .filter(|fact| fact.fact_kind == "interface_address")
    {
        if let Some(ip) = address(&fact.value) {
            owners.entry(ip).or_default().push(fact);
        }
    }
    for fact in facts {
        match fact.fact_kind.as_str() {
            "cluster_link" | "gateway" | "dns_server" => {
                let value = if fact.fact_kind == "cluster_link" {
                    fact.value
                        .split_once(':')
                        .map_or(fact.value.as_str(), |(_, address)| address)
                } else {
                    &fact.value
                };
                if let Some(ip) = address(value) {
                    if super::network_projection::is_noise_address(value) {
                        continue;
                    }
                    let remote = key(&fact.environment_object_id, "address", &ip.to_string());
                    let candidates = owners
                        .get(&ip)
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                        .iter()
                        .filter(|candidate| {
                            candidate.data_source_id == fact.data_source_id
                                || graph
                                    .memberships
                                    .get(&candidate.data_source_id)
                                    .zip(graph.memberships.get(&fact.data_source_id))
                                    .is_some_and(|(left, right)| !left.is_disjoint(right))
                        })
                        .copied()
                        .collect::<Vec<_>>();
                    let unique = candidates
                        .iter()
                        .map(|item| item.environment_object_id.as_str())
                        .collect::<std::collections::BTreeSet<_>>();
                    let target = if unique.len() == 1 {
                        unique.first().expect("one owner").to_string()
                    } else {
                        graph.node(
                            &remote,
                            "network",
                            "ip_address",
                            &ip.to_string(),
                            &fact.data_source_id,
                            Some(fact),
                        );
                        if unique.len() > 1 {
                            diagnostics.push(format!("multiple configured owners for {ip}"));
                            graph.nodes.get_mut(&remote).expect("address").status =
                                "conflict".into();
                        } else {
                            graph.nodes.get_mut(&remote).expect("address").status =
                                "missing".into();
                        }
                        remote
                    };
                    if target != fact.environment_object_id {
                        graph.edge(
                            &fact.environment_object_id,
                            &target,
                            if fact.fact_kind == "cluster_link" {
                                "configured_link"
                            } else {
                                "routes_to"
                            },
                            fact,
                        );
                    }
                }
            }
            "bridge_member" => append_bridge_member(graph, fact),
            "kubernetes_endpoint_slice" | "kubernetes_ingress" => resource_edge(graph, fact),
            _ => {}
        }
    }
}

fn append_bridge_member(graph: &mut NetworkProjection, fact: &Fact) {
    if super::network_projection::is_noise_interface(&fact.subject)
        || super::network_projection::is_noise_interface(&fact.value)
    {
        return;
    }
    let bridge = key(&fact.environment_object_id, "interface", &fact.subject);
    let port = key(&fact.environment_object_id, "interface", &fact.value);
    graph.node(
        &port,
        "network",
        "network_interface",
        &fact.value,
        &fact.data_source_id,
        Some(fact),
    );
    graph.edge(&bridge, &port, "contains", fact);
}

fn resource_edge(graph: &mut NetworkProjection, fact: &Fact) {
    let Some((field, value)) = fact.value.split_once('=') else {
        return;
    };
    let target_kind = match (fact.fact_kind.as_str(), field) {
        ("kubernetes_endpoint_slice", "service") | ("kubernetes_ingress", "backend") => {
            "kubernetes_service"
        }
        ("kubernetes_endpoint_slice", "node") => "kubernetes_node",
        _ => return,
    };
    let subject = if target_kind == "kubernetes_service" && !value.contains('/') {
        format!(
            "{}/{}",
            fact.subject
                .split_once('/')
                .map_or("default", |(namespace, _)| namespace),
            value
        )
    } else {
        value.to_string()
    };
    let scope = graph.scope(fact);
    let source = key(&scope, &fact.fact_kind, &fact.subject);
    let target = key(&scope, target_kind, &subject);
    if !graph.nodes.contains_key(&target) {
        graph.node(
            &target,
            "network",
            target_kind,
            &subject,
            &fact.data_source_id,
            Some(fact),
        );
        graph
            .nodes
            .get_mut(&target)
            .expect("network reference")
            .status = "missing".into();
    }
    graph.edge(
        &source,
        &target,
        if field == "node" { "runs_on" } else { "backs" },
        fact,
    );
}

fn address(value: &str) -> Option<IpAddr> {
    value.split('/').next()?.parse().ok()
}
