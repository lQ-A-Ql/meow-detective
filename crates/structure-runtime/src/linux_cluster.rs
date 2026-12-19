use std::collections::{BTreeMap, BTreeSet};

use domain::analysis_query::{
    LinuxDerivedSourceSummaryDto, LinuxEvidenceSetListItemDto, LinuxEvidenceSetMemberSummaryDto,
    LinuxEvidenceSetSummaryDto, LinuxTopologyEdgeSummaryDto, LinuxTopologyScopeSummaryDto,
};
use domain::CaseId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::LinuxClusterQueryRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::LinuxImportSetSummaryRecord as ImportSetRow;

use analysis_core::linux_evidence_facts::collect_linux_evidence_facts;
use source_reconstruction::cluster_service::{read_manifest_summary, ClusterServiceError, Result};

mod mdraid;

pub fn get_linux_evidence_set_summary(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    import_set_id: &str,
) -> Result<LinuxEvidenceSetSummaryDto> {
    let import_set = load_import_set(conn, case_id, import_set_id)?;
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
    let scopes = load_scopes(conn, case_id, import_set_id)?;
    let scope_ids = scopes
        .iter()
        .map(|scope| scope.id.clone())
        .collect::<BTreeSet<_>>();
    let edges = load_edges(conn, &scope_ids)?;
    let derived_sources = load_derived_sources(conn, import_set_id, &sources)?;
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
    if let Some(ceph_scope) = scopes.iter().find(|scope| scope.kind == "ceph") {
        match ceph_reconstruction::ceph_reconstruction::evidence_is_present(
            case_root,
            &ceph_scope.id,
        ) {
            Ok(true) => diagnostics.push("OSDMap/CRUSH evidence file is present".to_string()),
            Ok(false) => diagnostics.push(
                "OSDMap/CRUSH evidence is absent; RBD placement and replica closure are not proven"
                    .to_string(),
            ),
            Err(error) => diagnostics.push(format!(
                "OSDMap/CRUSH evidence could not be checked: {error}"
            )),
        }
    }
    let capability_level = capability_level(&import_set, &derived_sources);
    let mdraid_arrays = match mdraid::load_persisted_arrays(&derived_sources, &sources) {
        Ok(arrays) => arrays,
        Err(error) => {
            diagnostics.push(format!("MD RAID catalog unavailable: {error}"));
            Vec::new()
        }
    };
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
        mdraid_arrays,
        diagnostics,
    })
}

pub fn list_linux_evidence_sets(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
) -> Result<Vec<LinuxEvidenceSetListItemDto>> {
    Ok(LinuxClusterQueryRepo::new(conn).list_import_sets(case_id)?)
}

fn load_import_set(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
    import_set_id: &str,
) -> Result<ImportSetRow> {
    LinuxClusterQueryRepo::new(conn)
        .import_set(case_id, import_set_id)?
        .ok_or(ClusterServiceError::InvalidClusterId)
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
            let source_path = member.source_path;
            let source_kind = member.source_kind;
            let source_id = member.data_source_id;
            let import_state = member.import_state;
            let source = source_id.as_ref().and_then(|id| sources.get(id));
            let facts = source_id.as_ref().map(|source_id| {
                collect_linux_evidence_facts(
                    conn,
                    case_root,
                    case_id,
                    &domain::DataSourceId(source_id.clone()),
                )
            });
            Ok(LinuxEvidenceSetMemberSummaryDto {
                member_index,
                data_source_id: source_id,
                source_name: source
                    .map(|value| value.name.clone())
                    .unwrap_or_else(|| format!("member-{}", member_index + 1)),
                source_path: root_relative_path(root_path, &source_path),
                source_kind,
                import_state,
                hash_status: source
                    .map(|value| format!("{:?}", value.provenance.hash_status).to_ascii_lowercase())
                    .unwrap_or_else(|| "unknown".to_string()),
                provenance_status: source
                    .map(|value| {
                        format!("{:?}", value.provenance.provenance_status).to_ascii_lowercase()
                    })
                    .unwrap_or_else(|| "unknown".to_string()),
                hostname: facts.as_ref().and_then(|facts| facts.hostname.clone()),
                operating_system: facts
                    .as_ref()
                    .and_then(|facts| facts.operating_system.clone()),
                os_version: facts.as_ref().and_then(|facts| facts.os_version.clone()),
                kernel_version: facts
                    .as_ref()
                    .and_then(|facts| facts.kernel_version.clone()),
                addresses: facts
                    .as_ref()
                    .map(|facts| facts.addresses.clone())
                    .unwrap_or_default(),
                roles: facts
                    .as_ref()
                    .map(|facts| facts.roles.clone())
                    .unwrap_or_default(),
                services: facts
                    .as_ref()
                    .map(|facts| facts.services.clone())
                    .unwrap_or_default(),
                containers: facts
                    .as_ref()
                    .map(|facts| facts.containers.clone())
                    .unwrap_or_default(),
                diagnostics: facts.map(|facts| facts.diagnostics).unwrap_or_default(),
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

fn load_scopes(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
    import_set_id: &str,
) -> Result<Vec<LinuxTopologyScopeSummaryDto>> {
    Ok(LinuxClusterQueryRepo::new(conn).scopes(case_id, import_set_id)?)
}

fn load_edges(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    scope_ids: &BTreeSet<String>,
) -> Result<Vec<LinuxTopologyEdgeSummaryDto>> {
    Ok(LinuxClusterQueryRepo::new(conn).edges(scope_ids)?)
}

fn load_derived_sources(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    import_set_id: &str,
    sources: &BTreeMap<String, domain::DataSource>,
) -> Result<Vec<LinuxDerivedSourceSummaryDto>> {
    let repo = DataSourceRepo::new(conn);
    let Some(first) = sources.values().next() else {
        return Ok(Vec::new());
    };
    let case = repo.case_id(&first.id)?;
    let inputs = persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
        .derivation_parents(&case.0)?;
    let mut parents = BTreeMap::<String, Vec<String>>::new();
    for input in inputs {
        parents
            .entry(input.derived_source_id)
            .or_default()
            .push(input.parent_source_id);
    }
    let mut owned = LinuxImportSetRepo::new(conn)
        .find_members(import_set_id)?
        .into_iter()
        .filter_map(|member| member.data_source_id)
        .collect::<BTreeSet<_>>();
    loop {
        let next = parents
            .iter()
            .filter(|(source, parents)| {
                !owned.contains(*source)
                    && !parents.is_empty()
                    && parents.iter().all(|parent| owned.contains(parent))
            })
            .map(|(source, _)| source.clone())
            .collect::<Vec<_>>();
        if next.is_empty() {
            break;
        }
        owned.extend(next);
    }
    let mut derived = Vec::new();
    for source in sources.values() {
        if !parents.contains_key(&source.id.0) || !owned.contains(&source.id.0) {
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
