use std::collections::{BTreeMap, BTreeSet};

use domain::analysis_query::{
    LinuxDerivedSourceSummaryDto, LinuxEvidenceSetListItemDto, LinuxEvidenceSetMemberSummaryDto,
    LinuxEvidenceSetSummaryDto,
};
use domain::CaseId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::LinuxClusterQueryRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::LinuxImportSetSummaryRecord as ImportSetRow;

use analysis_core::linux_evidence_facts::collect_linux_evidence_facts;
use source_reconstruction::cluster_service::{read_manifest_summary, ClusterServiceError, Result};

pub fn get_linux_evidence_set_summary(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    import_set_id: &str,
) -> Result<LinuxEvidenceSetSummaryDto> {
    let query = LinuxClusterQueryRepo::new(conn);
    let import_set = query
        .import_set(case_id, import_set_id)?
        .ok_or(ClusterServiceError::InvalidClusterId)?;
    let manifest = read_manifest_summary(case_root, import_set_id).ok();
    let sources = DataSourceRepo::new(conn)
        .find_by_case(case_id)?
        .into_iter()
        .map(|source| (source.id.0.clone(), source))
        .collect::<BTreeMap<_, _>>();
    let members = load_members(
        conn,
        case_root,
        case_id,
        import_set_id,
        &import_set.root_path,
        &sources,
    )?;
    let scopes = query.scopes(case_id, import_set_id)?;
    let scope_ids = scopes
        .iter()
        .map(|scope| scope.id.clone())
        .collect::<BTreeSet<_>>();
    let edges = query.edges(&scope_ids)?;
    let derived_sources = load_derived_sources(conn, case_id, &members, &sources)?;
    let mut diagnostics = Vec::new();
    if import_set.state != "ready" {
        diagnostics.push(format!("import set state is {}", import_set.state));
    }
    if manifest.is_none() {
        diagnostics.push("linuxEvidenceSet manifest is missing or invalid".to_string());
    }
    if let Some(manifest) = &manifest {
        diagnostics.extend(manifest.diagnostics.iter().cloned());
    }
    if members.iter().any(|member| member.hash_status != "hashed") {
        diagnostics.push("one or more members lack completed source hash verification".to_string());
    }
    if scopes
        .iter()
        .any(|scope| scope.evidence_completeness != "complete")
    {
        diagnostics.push("topology scopes are partial or indeterminate".to_string());
    }
    let capability_level = capability_level(&import_set, &derived_sources);
    Ok(LinuxEvidenceSetSummaryDto {
        import_set_id: import_set.id,
        name: import_set.name,
        state: import_set.state,
        member_count: import_set.member_count,
        ready_count: import_set.ready_count,
        failed_count: import_set.failed_count,
        capability_level,
        manifest_digest: manifest.as_ref().map(|value| value.manifest_digest.clone()),
        manifest_schema_version: manifest.as_ref().map(|value| value.schema_version),
        collected_at: manifest.as_ref().map(|value| value.collected_at.clone()),
        members,
        scopes,
        edges,
        derived_sources,
        diagnostics,
    })
}

pub fn list_linux_evidence_sets(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
) -> Result<Vec<LinuxEvidenceSetListItemDto>> {
    Ok(LinuxClusterQueryRepo::new(conn).list_import_sets(case_id)?)
}

fn load_members(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    import_set_id: &str,
    root_path: &str,
    sources: &BTreeMap<String, domain::DataSource>,
) -> Result<Vec<LinuxEvidenceSetMemberSummaryDto>> {
    let rows = LinuxImportSetRepo::new(conn).find_members(import_set_id)?;
    rows.into_iter()
        .map(|member| {
            let member_index = member.member_index;
            let source_id = member.data_source_id;
            let source = source_id.as_ref().and_then(|id| sources.get(id));
            let facts = source
                .map(|source| collect_linux_evidence_facts(conn, case_root, case_id, &source.id))
                .unwrap_or_default();
            Ok(LinuxEvidenceSetMemberSummaryDto {
                member_index,
                data_source_id: source_id,
                source_name: source
                    .map(|value| value.name.clone())
                    .unwrap_or_else(|| format!("member-{}", member_index + 1)),
                source_path: root_relative_path(root_path, &member.source_path),
                source_kind: member.source_kind,
                import_state: member.import_state,
                hash_status: source
                    .map(|value| format!("{:?}", value.provenance.hash_status).to_ascii_lowercase())
                    .unwrap_or_else(|| "unknown".to_string()),
                provenance_status: source
                    .map(|value| {
                        format!("{:?}", value.provenance.provenance_status).to_ascii_lowercase()
                    })
                    .unwrap_or_else(|| "unknown".to_string()),
                hostname: facts.hostname,
                operating_system: facts.operating_system,
                os_version: facts.os_version,
                kernel_version: facts.kernel_version,
                addresses: facts.addresses,
                roles: facts.roles,
                services: facts.services,
                containers: facts.containers,
                diagnostics: facts.diagnostics,
            })
        })
        .collect::<Result<Vec<_>>>()
}

fn root_relative_path(root_path: &str, source_path: &str) -> String {
    let root = std::path::Path::new(root_path);
    let source = std::path::Path::new(source_path);
    source
        .strip_prefix(root)
        .ok()
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| {
            source
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "member".to_string())
        })
}

fn load_derived_sources(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case: &CaseId,
    members: &[LinuxEvidenceSetMemberSummaryDto],
    sources: &BTreeMap<String, domain::DataSource>,
) -> Result<Vec<LinuxDerivedSourceSummaryDto>> {
    let repo = DataSourceRepo::new(conn);
    let inputs = persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
        .derivation_parents(&case.0)?;
    let mut parents = BTreeMap::<String, Vec<String>>::new();
    for input in inputs {
        parents
            .entry(input.derived_source_id)
            .or_default()
            .push(input.parent_source_id);
    }
    let mut owned = members
        .iter()
        .filter_map(|member| member.data_source_id.as_deref())
        .collect::<BTreeSet<_>>();
    loop {
        let next = parents
            .iter()
            .filter(|(source, parents)| {
                !owned.contains(source.as_str())
                    && parents.iter().all(|parent| owned.contains(parent.as_str()))
            })
            .map(|(source, _)| source.as_str())
            .collect::<Vec<_>>();
        if next.is_empty() {
            break;
        }
        owned.extend(next);
    }
    let mut derived = Vec::new();
    for source in sources.values() {
        if !parents.contains_key(&source.id.0) || !owned.contains(source.id.0.as_str()) {
            continue;
        }
        derived.push(LinuxDerivedSourceSummaryDto {
            data_source_id: source.id.0.clone(),
            kind: source.kind.to_string(),
            import_state: repo
                .find_storage(&source.id)?
                .map(|storage| storage.import_state)
                .unwrap_or_else(|| "unknown".to_string()),
            provenance_status: format!("{:?}", source.provenance.provenance_status)
                .to_ascii_lowercase(),
            source_path: source.source_path.display().to_string(),
        });
    }
    Ok(derived)
}

fn capability_level(
    import_set: &ImportSetRow,
    derived_sources: &[LinuxDerivedSourceSummaryDto],
) -> String {
    if derived_sources
        .iter()
        .any(|source| source.import_state == "ready")
    {
        "bounded_preview".to_string()
    } else if import_set.ready_count > 0 {
        "metadata_only".to_string()
    } else {
        "unsupported".to_string()
    }
}
