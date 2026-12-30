use domain::infrastructure_graph::{
    InfrastructureEvidence, InfrastructureGraphEdge as Edge, InfrastructureGraphNode as Node,
};
use domain::CaseId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbResult;

pub(super) fn append(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case: &CaseId,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) -> DbResult<()> {
    let repo = DataSourceRepo::new(conn);
    let sources = repo.find_by_case_with_storage(case)?;
    for member in StorageObjectRepo::new(conn).lvm_members(&case.0)? {
        append_lvm(member, nodes, edges);
    }
    for (source, storage) in &sources {
        let id = format!("data-source:{}", source.id.0);
        let state = storage.import_state.as_str();
        nodes.push(node(
            &id,
            &source.kind.to_string(),
            &source.name,
            &source.id.0,
            state,
            "source.registry",
        ));
        if !matches!(state, "ready" | "ready_metadata") {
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
    member: persistence_sqlite::repositories::LvmMember,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) {
    nodes.push(node(
        &member.vg_id,
        "volume_group",
        &member.vg_name,
        &member.source,
        "observed",
        "fs-lvm",
    ));
    nodes.push(node(
        &member.pv_id,
        "lvm_physical_volume",
        &member.pv_uuid,
        &member.parent,
        "observed",
        "fs-lvm",
    ));
    nodes.push(node(
        &member.lv_id,
        "logical_volume",
        &member.lv_name,
        &member.source,
        "observed",
        "fs-lvm",
    ));
    edges.push(edge(
        &format!("data-source:{}", member.parent),
        &member.pv_id,
        "contains",
        &member.parent,
        "fs-lvm",
    ));
    edges.push(edge(
        &member.pv_id,
        &member.vg_id,
        "member_of",
        &member.parent,
        "fs-lvm",
    ));
    edges.push(edge(
        &member.vg_id,
        &member.lv_id,
        "contains",
        &member.source,
        "fs-lvm",
    ));
    edges.push(edge(
        &member.lv_id,
        &format!("data-source:{}", member.source),
        "materializes_as",
        &member.source,
        "source.revision",
    ));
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
