use domain::infrastructure_graph::{
    InfrastructureEvidence, InfrastructureGraphEdge as Edge, InfrastructureGraphNode as Node,
};
use domain::{
    structure::{SourceRevisionRef, StorageObjectVersion},
    CaseId, DataSourceKind,
};
use evidence_access::datasource_service::normalize_lvm_uuid_for_match;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbResult;
use std::collections::BTreeMap;

pub(super) fn append(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case: &CaseId,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) -> DbResult<()> {
    let repo = DataSourceRepo::new(conn);
    let sources = repo.find_by_case(case)?;
    let mut paths = BTreeMap::new();
    let mut versions = BTreeMap::new();
    for source in &sources {
        versions.insert(
            source.id.0.clone(),
            StorageObjectRepo::new(conn).versions_for_source(&case.0, &source.id.0)?,
        );
        paths.insert(
            source.source_path.to_string_lossy().into_owned(),
            source.id.0.clone(),
        );
        if let Some(path) = &source.provenance.canonical_source_path {
            paths.insert(path.to_string_lossy().into_owned(), source.id.0.clone());
        }
    }
    for source in &sources {
        let id = format!("data-source:{}", source.id.0);
        let state = repo
            .find_storage(&source.id)?
            .map(|storage| storage.import_state)
            .unwrap_or_else(|| "missing".into());
        nodes.push(node(
            &id,
            &source.kind.to_string(),
            &source.name,
            &source.id.0,
            &state,
            "source.registry",
        ));
        if source.kind == DataSourceKind::LvmLogicalVolume {
            append_lvm(conn, case, source, &paths, &versions, nodes, edges)?;
        }
        if !matches!(state.as_str(), "ready" | "ready_metadata") {
            continue;
        }
        append_partitions(conn, root, case, source, nodes, edges)?;
    }
    for parent in SourceRevisionRepo::new(conn).derivation_parents(&case.0)? {
        edges.push(edge(
            &format!("data-source:{}", parent.parent_source_id),
            &format!("data-source:{}", parent.derived_source_id),
            "produces",
            &parent.parent_source_id,
            "source.revision",
        ));
    }
    Ok(())
}

fn append_partitions(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case: &CaseId,
    source: &domain::DataSource,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) -> DbResult<()> {
    let ready =
        source_kernel::source_db::open_reconstruction_source_by_id(conn, root, case, &source.id)
            .map_err(|error| error.into_db_error())?;
    let partitions =
        evidence_access::datasource_service::PartitionQueryRepo::new(&ready.connection)
            .find_by_data_source(&source.id.0)?;
    let id = format!("data-source:{}", source.id.0);
    for partition in partitions {
        let partition_id = format!("{id}:partition:{}", partition.partition_index);
        nodes.push(node(
            &partition_id,
            "partition",
            &format!("P{}", partition.partition_index),
            &source.id.0,
            &partition.status,
            "partition.catalog",
        ));
        edges.push(edge(
            &id,
            &partition_id,
            "contains",
            &source.id.0,
            "partition.catalog",
        ));
        if let Some(filesystem) = partition
            .filesystem
            .filter(|kind| !matches!(kind.as_str(), "LVM" | "BitLocker"))
        {
            let fs = format!("{partition_id}:filesystem");
            nodes.push(node(
                &fs,
                "filesystem",
                &filesystem,
                &source.id.0,
                &partition.status,
                "filesystem.probe",
            ));
            edges.push(edge(
                &partition_id,
                &fs,
                "contains",
                &source.id.0,
                "filesystem.probe",
            ));
        }
    }
    Ok(())
}

fn append_lvm(
    conn: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
    source: &domain::DataSource,
    paths: &BTreeMap<String, String>,
    versions: &BTreeMap<String, Vec<StorageObjectVersion>>,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) -> DbResult<()> {
    let plan = evidence_access::storage_pools::read_lvm_descriptor(&source.source_path)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let inputs = SourceRevisionRepo::new(conn).inputs(&case.0, &source.id.0)?;
    let vg_id = native_identity(versions, &inputs, "lvm.vg_uuid", &plan.vg_uuid)?;
    nodes.push(node(
        &vg_id,
        "volume_group",
        &plan.vg_name,
        &source.id.0,
        "observed",
        "fs-lvm",
    ));
    append_logical_volume(source, &plan, &inputs, versions, &vg_id, nodes, edges)?;
    for pv in plan.sources {
        let parent = paths.get(&pv.source_path).ok_or_else(|| {
            persistence_sqlite::DbError::System(
                "LVM physical source has no registered graph parent".into(),
            )
        })?;
        let parent_revision = inputs
            .iter()
            .find(|input| &input.source_id == parent)
            .ok_or_else(|| {
                persistence_sqlite::DbError::System("LVM graph input revision is absent".into())
            })?;
        let pv_id = native_identity(
            versions,
            std::slice::from_ref(parent_revision),
            "lvm.pv_uuid",
            &pv.pv_uuid,
        )?;
        nodes.push(node(
            &pv_id,
            "lvm_physical_volume",
            &pv.pv_uuid,
            parent,
            "observed",
            "fs-lvm",
        ));
        edges.push(edge(
            &format!("data-source:{parent}"),
            &pv_id,
            "contains",
            parent,
            "fs-lvm",
        ));
        edges.push(edge(&pv_id, &vg_id, "member_of", parent, "fs-lvm"));
    }
    Ok(())
}

fn append_logical_volume(
    source: &domain::DataSource,
    plan: &evidence_access::storage_pools::LvmVolumePlan,
    inputs: &[SourceRevisionRef],
    versions: &BTreeMap<String, Vec<StorageObjectVersion>>,
    vg_id: &str,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) -> DbResult<()> {
    let lv_id = native_identity(versions, inputs, "lvm.lv_uuid", &plan.lv_uuid)?;
    if let Some(outputs) = versions.get(&source.id.0) {
        for version in outputs {
            if version.version_kind == domain::structure::StorageObjectVersionKind::DerivedOutput
                && version.storage_object_id != lv_id
            {
                // The native LV and its published data source already represent this output.
                nodes.retain(|node| node.id != version.storage_object_id);
                for edge in edges.iter_mut() {
                    if edge.source_id == version.storage_object_id {
                        edge.source_id = lv_id.clone();
                    }
                    if edge.target_id == version.storage_object_id {
                        edge.target_id = lv_id.clone();
                    }
                }
            }
        }
    }
    nodes.push(node(
        &lv_id,
        "logical_volume",
        &plan.lv_name,
        &source.id.0,
        "observed",
        "fs-lvm",
    ));
    edges.push(edge(vg_id, &lv_id, "contains", &source.id.0, "fs-lvm"));
    edges.push(edge(
        &lv_id,
        &format!("data-source:{}", source.id.0),
        "materializes_as",
        &source.id.0,
        "source.revision",
    ));
    Ok(())
}

fn native_identity(
    versions: &BTreeMap<String, Vec<StorageObjectVersion>>,
    inputs: &[SourceRevisionRef],
    space: &str,
    uuid: &str,
) -> DbResult<String> {
    let mut matches = std::collections::BTreeSet::new();
    for input in inputs {
        for version in versions.get(&input.source_id).into_iter().flatten() {
            if version.native_object_id.identity_space == space
                && normalize_lvm_uuid_for_match(&version.native_object_id.native_id)
                    == normalize_lvm_uuid_for_match(uuid)
                && version.parent_source_revisions.contains(input)
            {
                matches.insert(version.storage_object_id.clone());
            }
        }
    }
    if matches.len() > 1 {
        return Err(persistence_sqlite::DbError::System(
            "LVM graph native object identity is ambiguous".into(),
        ));
    }
    if let Some(id) = matches.into_iter().next() {
        return Ok(id);
    }
    let mut parents = inputs
        .iter()
        .map(|input| input.source_id.as_str())
        .collect::<Vec<_>>();
    parents.sort_unstable();
    parents.dedup();
    let case = &inputs
        .first()
        .ok_or_else(|| persistence_sqlite::DbError::System("LVM graph inputs are absent".into()))?
        .case_id;
    domain::structure::NativeObjectId::new(
        "fs-lvm",
        space,
        normalize_lvm_uuid_for_match(uuid),
        format!("{case}:{}", parents.join("\u{1f}")),
    )
    .map(|identity| identity.storage_object_id())
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}

fn node(id: &str, kind: &str, name: &str, source: &str, status: &str, parser: &str) -> Node {
    Node {
        id: id.into(),
        domain: "storage".into(),
        kind: kind.into(),
        name: name.into(),
        status: status.into(),
        confidence: "observed".into(),
        provenance_json: "{}".into(),
        version: None,
        source_ids: vec![source.into()],
        evidence: vec![evidence(source, parser)],
    }
}

fn edge(from: &str, to: &str, relation: &str, source: &str, parser: &str) -> Edge {
    Edge {
        source_id: from.into(),
        target_id: to.into(),
        relation_kind: relation.into(),
        confidence: "observed".into(),
        provenance_json: "{}".into(),
        evidence: vec![evidence(source, parser)],
    }
}

fn evidence(source: &str, parser: &str) -> InfrastructureEvidence {
    InfrastructureEvidence {
        data_source_id: source.into(),
        evidence_ref: None,
        source_path: None,
        line_number: None,
        parser: parser.into(),
        assertion_kind: "registered_metadata".into(),
    }
}
