use std::collections::BTreeMap;

use domain::FileEntry;

use super::{
    helpers::{edge_record, membership_record, pve_qemu_vm_id, scope_record},
    SourceTopologyFacts,
};
use crate::cluster_service::{TopologyEdgeKind, TopologyMemberRole, TopologyScopeKind};

pub(super) fn observe(facts: &mut SourceTopologyFacts, mut files: Vec<FileEntry>) {
    if files.is_empty() {
        return;
    }
    files.sort_by(|left, right| left.path.cmp(&right.path).then(left.id.0.cmp(&right.id.0)));
    let source = &facts.capture.source;
    let scope_id = format!("scope:pve:{}", facts.projection_id);
    facts.scopes.push(scope_record(
        &scope_id,
        &source.case_id,
        TopologyScopeKind::Pve,
        "PVE candidate scope".to_string(),
        "partial",
    ));
    facts.memberships.push(membership_record(
        &scope_id,
        &source.source_id,
        TopologyMemberRole::Host,
        facts.member_index,
        "source-local artifact projection",
    ));
    facts.edges.push(edge_record(
        &scope_id,
        &format!(
            "scope:physical-host:{}:{}",
            facts.projection_id, source.source_id
        ),
        TopologyEdgeKind::Manages,
        "PVE configuration evidence",
    ));
    let mut virtual_machines = BTreeMap::<String, Vec<FileEntry>>::new();
    for file in &files {
        if let Some(vm_id) = pve_qemu_vm_id(&file.path) {
            virtual_machines
                .entry(vm_id)
                .or_default()
                .push(file.clone());
        }
    }
    facts.scope_file_basis.insert(scope_id.clone(), files);
    for (vm_id, evidence) in virtual_machines {
        observe_virtual_machine(facts, &scope_id, &vm_id, evidence);
    }
}

fn observe_virtual_machine(
    facts: &mut SourceTopologyFacts,
    pve_scope_id: &str,
    vm_id: &str,
    files: Vec<FileEntry>,
) {
    let source = &facts.capture.source;
    let scope_id = format!(
        "scope:vm:{}:{}:{vm_id}",
        facts.projection_id, source.source_id
    );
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
        facts.member_index,
        &format!("PVE VM configuration: {}", files[0].path),
    ));
    facts.edges.push(edge_record(
        pve_scope_id,
        &scope_id,
        TopologyEdgeKind::Hosts,
        "PVE QEMU virtual-machine configuration",
    ));
    facts.scope_file_basis.insert(scope_id, files);
}
