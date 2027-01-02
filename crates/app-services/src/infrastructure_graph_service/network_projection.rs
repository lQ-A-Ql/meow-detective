use domain::infrastructure_graph::{
    InfrastructureEvidence as Evidence, InfrastructureGraphEdge as Edge,
    InfrastructureGraphNode as Node, InfrastructureNetworkFact as Fact,
};
use domain::CaseId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::TopologyScopeRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbResult;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct NetworkProjection {
    pub nodes: BTreeMap<String, Node>,
    pub edges: Vec<Edge>,
    pub scopes: BTreeMap<String, Vec<String>>,
    pub memberships: BTreeMap<String, BTreeSet<String>>,
}

pub(super) fn append(
    conn: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
    facts: &[Fact],
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
    diagnostics: &mut Vec<String>,
) -> DbResult<()> {
    let names = DataSourceRepo::new(conn)
        .find_by_case(case)?
        .into_iter()
        .map(|item| (item.id.0, item.name))
        .collect::<BTreeMap<_, _>>();
    let mut graph = NetworkProjection {
        nodes: BTreeMap::new(),
        edges: Vec::new(),
        scopes: BTreeMap::new(),
        memberships: BTreeMap::new(),
    };
    let memberships = TopologyScopeRepo::new(conn).case_memberships(&case.0)?;
    for member in &memberships {
        graph
            .memberships
            .entry(member.data_source_id.clone())
            .or_default()
            .insert(member.scope_id.clone());
        if member.scope_kind == "kubernetes" {
            graph
                .scopes
                .entry(member.data_source_id.clone())
                .or_default()
                .push(member.scope_id.clone());
        }
        graph.node(
            &member.scope_id,
            "environment",
            &member.scope_kind,
            &member.scope_name,
            &member.data_source_id,
            None,
        );
    }
    for (host, source) in persistence_sqlite::repositories::InfrastructureNetworkFactRepo::new(conn)
        .list_host_sources(&case.0)?
    {
        let name = names.get(&source).map_or(source.as_str(), String::as_str);
        graph.node(&host, "environment", "os_instance", name, &source, None);
        graph.edges.push(Edge {
            source_id: host,
            target_id: format!("data-source:{source}"),
            relation_kind: "evidence_from".into(),
            confidence: "observed".into(),
            provenance_json: "{}".into(),
            evidence: Vec::new(),
        });
    }
    let mut hosts_by_source = BTreeMap::<&str, BTreeSet<&str>>::new();
    for fact in facts {
        if graph.memberships.contains_key(&fact.data_source_id) {
            hosts_by_source
                .entry(&fact.data_source_id)
                .or_default()
                .insert(&fact.environment_object_id);
        }
        let name = names
            .get(&fact.data_source_id)
            .map_or(fact.data_source_id.as_str(), String::as_str);
        graph.node(
            &fact.environment_object_id,
            "environment",
            "os_instance",
            name,
            &fact.data_source_id,
            Some(fact),
        );
        graph.project_fact(fact);
    }
    super::network_relations::append(&mut graph, facts, diagnostics);
    for member in &memberships {
        let Some(hosts) = hosts_by_source.get(member.data_source_id.as_str()) else {
            continue;
        };
        for &host in hosts {
            graph.edges.push(Edge {
                source_id: member.scope_id.clone(),
                target_id: host.to_owned(),
                relation_kind: "contains".into(),
                confidence: member.confidence.clone(),
                provenance_json: member.provenance_json.clone(),
                evidence: Vec::new(),
            });
        }
    }
    nodes.extend(graph.nodes.into_values());
    edges.extend(graph.edges);
    Ok(())
}

impl NetworkProjection {
    pub fn scope(&self, fact: &Fact) -> String {
        match self.scopes.get(&fact.data_source_id) {
            Some(ids) if ids.len() == 1 => ids[0].clone(),
            _ => fact.environment_object_id.clone(),
        }
    }

    pub fn node(
        &mut self,
        id: &str,
        domain: &str,
        kind: &str,
        name: &str,
        source: &str,
        fact: Option<&Fact>,
    ) {
        let node = self.nodes.entry(id.into()).or_insert_with(|| Node {
            id: id.into(),
            domain: domain.into(),
            kind: kind.into(),
            name: name.into(),
            status: "observed".into(),
            confidence: "candidate".into(),
            provenance_json: "{}".into(),
            source_ids: Vec::new(),
            evidence: Vec::new(),
            version: None,
        });
        if !node.source_ids.iter().any(|id| id == source) {
            node.source_ids.push(source.into());
        }
        if let Some(fact) = fact {
            let evidence = evidence(fact);
            if !node.evidence.contains(&evidence) {
                node.evidence.push(evidence);
            }
        }
    }

    pub fn edge(&mut self, from: &str, to: &str, kind: &str, fact: &Fact) {
        self.edges.push(Edge {
            source_id: from.into(),
            target_id: to.into(),
            relation_kind: kind.into(),
            confidence: fact.confidence.clone(),
            provenance_json: "{}".into(),
            evidence: vec![evidence(fact)],
        });
    }

    fn project_fact(&mut self, fact: &Fact) {
        if fact.fact_kind.starts_with("kubernetes_") && !fact.fact_kind.ends_with("version") {
            let id = key(&self.scope(fact), &fact.fact_kind, &fact.subject);
            self.node(
                &id,
                "network",
                &fact.fact_kind,
                &fact.subject,
                &fact.data_source_id,
                Some(fact),
            );
            self.edge(&fact.environment_object_id, &id, "observes", fact);
        }
        match fact.fact_kind.as_str() {
            "interface_address" | "gateway" | "bridge_member" => {
                if is_noise_interface(&fact.subject) {
                    return;
                }
                let interface = key(&fact.environment_object_id, "interface", &fact.subject);
                self.node(
                    &interface,
                    "network",
                    "network_interface",
                    &fact.subject,
                    &fact.data_source_id,
                    Some(fact),
                );
                self.edge(&fact.environment_object_id, &interface, "contains", fact);
                if fact.fact_kind == "interface_address" && !is_noise_address(&fact.value) {
                    let address = key(&fact.environment_object_id, "address", &fact.value);
                    self.node(
                        &address,
                        "network",
                        "ip_address",
                        &fact.value,
                        &fact.data_source_id,
                        Some(fact),
                    );
                    self.edge(&interface, &address, "binds_to", fact);
                }
            }
            "cni_network" => {
                let id = key(
                    &fact.environment_object_id,
                    "cni_network",
                    fact.evidence_ref.local_id().unwrap_or(""),
                );
                self.node(
                    &id,
                    "network",
                    "cni_network",
                    &fact.source_path,
                    &fact.data_source_id,
                    Some(fact),
                );
                if fact.subject == "name" {
                    self.nodes.get_mut(&id).expect("CNI configuration").name = fact.value.clone();
                }
                self.edge(&fact.environment_object_id, &id, "uses_network", fact);
                if fact.subject == "subnet" {
                    let subnet = key(&id, "network_subnet", &fact.value);
                    self.node(
                        &subnet,
                        "network",
                        "network_subnet",
                        &fact.value,
                        &fact.data_source_id,
                        Some(fact),
                    );
                    self.edge(&id, &subnet, "contains", fact);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn is_noise_interface(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("lo")
}

pub(super) fn is_noise_address(value: &str) -> bool {
    let Some(ip) = value
        .split('/')
        .next()
        .and_then(|part| part.trim().parse::<std::net::IpAddr>().ok())
    else {
        return false;
    };
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

pub(super) fn key(scope: &str, kind: &str, identity: &str) -> String {
    let bytes = serde_json::to_vec(&(scope, kind, identity)).expect("network identity serializes");
    format!("network:{}", blake3::hash(&bytes))
}

pub(super) fn evidence(fact: &Fact) -> Evidence {
    Evidence {
        data_source_id: fact.data_source_id.clone(),
        evidence_ref: Some(fact.evidence_ref.clone()),
        source_path: Some(fact.source_path.clone()),
        line_number: Some(fact.line_number),
        parser: fact.parser.clone(),
        assertion_kind: fact.assertion_kind.clone(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/infrastructure_graph_service/network_projection.rs"]
mod tests;
