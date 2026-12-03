use super::{
    helpers::{edge_record, membership_record, scope_record},
    SourceTopologyFacts,
};
use crate::cluster_service::{TopologyEdgeKind, TopologyMemberRole, TopologyScopeKind};

pub(super) fn observe(facts: &mut SourceTopologyFacts) {
    let source = &facts.capture.source;
    let host_id = format!(
        "scope:physical-host:{}:{}",
        facts.projection_id, source.source_id
    );
    let os_id = format!("scope:os:{}:{}", facts.projection_id, source.source_id);
    facts.scopes.push(scope_record(
        &host_id,
        &source.case_id,
        TopologyScopeKind::PhysicalHost,
        format!("Host evidence {}", source.source_id),
        "partial",
    ));
    facts.scopes.push(scope_record(
        &os_id,
        &source.case_id,
        TopologyScopeKind::OsInstance,
        format!("Linux system evidence {}", source.source_id),
        "partial",
    ));
    facts.memberships.push(membership_record(
        &host_id,
        &source.source_id,
        TopologyMemberRole::Host,
        facts.member_index,
        "catalog",
    ));
    facts.memberships.push(membership_record(
        &os_id,
        &source.source_id,
        TopologyMemberRole::OsRoot,
        facts.member_index,
        "catalog",
    ));
    facts.edges.push(edge_record(
        &host_id,
        &os_id,
        TopologyEdgeKind::Hosts,
        "operating-system catalog from physical-host evidence",
    ));
}
