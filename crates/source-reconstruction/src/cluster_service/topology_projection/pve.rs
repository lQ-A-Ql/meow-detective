use std::collections::BTreeMap;

use domain::{
    investigation::RelationObservation, FileEntry, InfrastructureRelationKind, TopologyMemberRole,
    TopologyScopeKind,
};

use super::{
    configuration::Configuration,
    helpers::{edge_record, membership_record, pve_qemu_vm_id, scope_record, source_storage},
    SourceTopologyFacts,
};

pub(super) fn observe(
    facts: &mut SourceTopologyFacts,
    mut files: Vec<FileEntry>,
    config: &Configuration,
    root: &str,
) {
    if files.is_empty() {
        return;
    }
    files.sort_by(|left, right| left.path.cmp(&right.path).then(left.id.0.cmp(&right.id.0)));
    let source = &facts.capture.source;
    let identity = identity(config);
    let scope_id = match &identity {
        Some((key, _)) => format!("scope:pve:{}:{key}", source.case_id),
        None => format!("scope:pve:{}{root}", source.source_id),
    };
    let mut scope = scope_record(
        &scope_id,
        &source.case_id,
        TopologyScopeKind::Pve,
        "PVE candidate scope".to_string(),
        "partial",
    );
    let relations = facts.relations.entry(scope_id.clone()).or_default();
    relations.push(source_storage(&scope_id, &source.source_id));
    if let Some((key, cluster)) = &identity {
        scope.identity_fingerprint = Some(key.clone());
        scope.identity_state = "proven".into();
        scope.name = format!("PVE {}", cluster.cluster.name);
        let file_id = files
            .iter()
            .find(|file| file.name == ".members" && !file.deleted && !file.encrypted)
            .map(|file| file.id.0.clone());
        for (name, node) in &cluster.nodelist {
            let observation = RelationObservation {
                source_id: scope_id.clone(),
                target_id: format!("{scope_id}:node:{}", node.id),
                role: "manages".into(),
                source_label: scope.name.clone(),
                target_label: name.clone(),
                confidence: "proven".into(),
                file_id: file_id.clone(),
                version: Some(cluster.cluster.version.to_string()),
                observed_at: None,
                storage: None,
            };
            if name == &cluster.nodename {
                let os = format!("scope:os:{}:{root}", source.source_id);
                relations.push(RelationObservation {
                    source_id: observation.target_id.clone(),
                    target_id: if facts.scope_file_basis.contains_key(&os) {
                        os
                    } else {
                        source.source_id.clone()
                    },
                    source_label: name.clone(),
                    target_label: format!("{}{root}", source.source_id),
                    role: "observed_on".into(),
                    ..observation.clone()
                });
            }
            relations.push(observation);
        }
    }
    facts.scopes.push(scope);
    facts.memberships.push(membership_record(
        &scope_id,
        &source.source_id,
        if identity.is_some() {
            TopologyMemberRole::Host
        } else {
            TopologyMemberRole::Unknown
        },
        "PVE configuration",
    ));
    let virtual_machines = machine_files(&files);
    facts
        .scope_file_basis
        .entry(scope_id.clone())
        .or_default()
        .extend(files);
    for (vm_id, evidence) in virtual_machines {
        observe_virtual_machine(
            facts,
            &scope_id,
            &vm_id,
            evidence,
            config,
            identity.as_ref().map(|(_, cluster)| *cluster),
        );
    }
}

fn machine_files(files: &[FileEntry]) -> BTreeMap<String, Vec<FileEntry>> {
    let mut machines = BTreeMap::<String, Vec<FileEntry>>::new();
    for file in files.iter().filter(|file| file.is_file() && !file.deleted) {
        if let Some(vm_id) = pve_qemu_vm_id(&file.path) {
            machines.entry(vm_id).or_default().push(file.clone());
        }
    }
    machines
}

fn identity(config: &Configuration) -> Option<(String, &super::configuration::Members)> {
    let [members] = config.clusters.as_slice() else {
        return None;
    };
    let cluster = &members.cluster;
    if config.authorities.len() != 1
        || cluster.name.trim().is_empty()
        || cluster.name.len() > 255
        || cluster.version == 0
        || !members.nodelist.contains_key(&members.nodename)
        || members
            .nodelist
            .iter()
            .any(|(name, node)| name.trim().is_empty() || node.id == 0)
    {
        return None;
    }
    let ids = members
        .nodelist
        .values()
        .map(|node| node.id)
        .collect::<std::collections::BTreeSet<_>>();
    if ids.len() != members.nodelist.len() {
        return None;
    }
    let key = domain::structure::canonical_blake3(
        "pve-cluster-identity-v1",
        &(&cluster.name, &config.authorities),
    )
    .ok()?;
    Some((key, members))
}

fn observe_virtual_machine(
    facts: &mut SourceTopologyFacts,
    pve_scope_id: &str,
    vm_id: &str,
    files: Vec<FileEntry>,
    config: &Configuration,
    cluster: Option<&super::configuration::Members>,
) {
    let source = &facts.capture.source;
    let scope_id = format!("{pve_scope_id}:vm:{vm_id}");
    let relations = facts.relations.entry(pve_scope_id.into()).or_default();
    for file in &files {
        let machine = config.virtual_machines.get(&file.id.0);
        let observation = RelationObservation {
            source_id: pve_scope_id.into(),
            target_id: scope_id.clone(),
            source_label: "PVE".into(),
            target_label: format!("VM {vm_id}"),
            role: "hosts".into(),
            confidence: if cluster.is_some() && machine.is_some() {
                "proven"
            } else {
                "candidate"
            }
            .into(),
            file_id: Some(file.id.0.clone()),
            version: machine.map(|m| m.digest.clone()),
            observed_at: None,
            storage: None,
        };
        if let Some(cluster) = cluster {
            let path = file.path.replace('\\', "/");
            let node_name = path
                .split_once("etc/pve/nodes/")
                .and_then(|(_, tail)| tail.split_once('/').map(|(name, _)| name))
                .unwrap_or(&cluster.nodename);
            if let Some(node) = cluster.nodelist.get(node_name) {
                relations.push(RelationObservation {
                    source_id: format!("{pve_scope_id}:node:{}", node.id),
                    source_label: node_name.into(),
                    role: "manages".into(),
                    ..observation.clone()
                });
            }
        }
        if let Some(machine) = machine {
            for (slot, volume) in &machine.drives {
                relations.push(RelationObservation {
                    source_id: scope_id.clone(),
                    target_id: format!("{pve_scope_id}:volume:{volume}"),
                    source_label: format!("VM {vm_id} · {slot}"),
                    target_label: volume.clone(),
                    role: "consumes_storage".into(),
                    confidence: "candidate".into(),
                    storage: config.storage_reference(volume),
                    ..observation.clone()
                });
            }
        }
        relations.push(observation);
    }
    facts.scopes.push(scope_record(
        &scope_id,
        &source.case_id,
        TopologyScopeKind::VirtualMachine,
        format!("PVE virtual machine {vm_id}"),
        "partial",
    ));
    facts.memberships.push(membership_record(
        &scope_id,
        &source.source_id,
        TopologyMemberRole::VirtualMachine,
        &format!("PVE VM configuration: {}", files[0].path),
    ));
    facts.edges.push(edge_record(
        pve_scope_id,
        &scope_id,
        InfrastructureRelationKind::Hosts,
        "PVE QEMU virtual-machine configuration",
    ));
    facts
        .scope_file_basis
        .entry(scope_id)
        .or_default()
        .extend(files);
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster_service/topology_pve.rs"]
mod tests;
