use super::{
    helpers::{membership_record, scope_record},
    SourceTopologyFacts,
};
use crate::cluster_service::{TopologyMemberRole, TopologyScopeKind};
use domain::{EntryType, FileEntry};

pub(super) fn observe(facts: &mut SourceTopologyFacts, entry: &FileEntry) {
    if entry.deleted || entry.entry_type != EntryType::File {
        return;
    }
    let path = entry.path.replace('\\', "/");
    let relative = infrastructure::paths::strip_partition_marker_prefix(&path).unwrap_or(&path);
    if !matches!(
        relative.trim_start_matches('/'),
        "etc/os-release" | "usr/lib/os-release" | "etc/machine-id"
    ) {
        return;
    }
    let root = path.trim_end_matches(relative).trim_matches('/');
    let source = &facts.capture.source;
    let id = format!("scope:os:{}:{root}", source.source_id);
    let files = facts.scope_file_basis.entry(id.clone()).or_default();
    if files.is_empty() {
        facts.scopes.push(scope_record(
            &id,
            &source.case_id,
            TopologyScopeKind::OsInstance,
            format!("Linux {root}"),
            "partial",
        ));
        facts.memberships.push(membership_record(
            &id,
            &source.source_id,
            TopologyMemberRole::OsRoot,
            "Linux system identity files",
        ));
    }
    files.push(entry.clone());
}
