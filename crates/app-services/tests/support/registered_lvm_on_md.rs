use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::{
    structure::{ByteRange, SourceRevisionRef},
    CaseId, DataSourceId,
};
use evidence_access::file_service;
use evidence_access::{
    lvm::{discover_volumes_from_registered_sources, RegisteredPvInput},
    structure_access::{plan_registered_block_mapping, NativeBlockMapping},
};
use persistence_source::control as source_db;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use sha2::{Digest, Sha256};
use source_reconstruction::cluster_service;

pub fn verify_registered_lvm_on_md(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    md_source: &DataSourceId,
    physical: &[SourceRevisionRef],
    expected: &[u8],
) {
    let cancel = AtomicBool::new(false);
    let md = SourceRevisionRepo::new(connection)
        .current(&case.0, &md_source.0)
        .unwrap()
        .0;
    let plans = discover_volumes_from_registered_sources(
        connection,
        root,
        &[RegisteredPvInput {
            source: md.clone(),
            offset: 0,
        }],
        &cancel,
    )
    .unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.sources.len(), 1);
    assert_eq!(plan.sources[0].source_kind, domain::DataSourceKind::MdRaid);
    let source = cluster_service::materialize_lvm_volume_with_cancel(
        connection,
        root,
        case,
        plan,
        std::slice::from_ref(&md),
        &cancel,
    )
    .unwrap();
    let reference = SourceRevisionRepo::new(connection)
        .current(&case.0, &source.id.0)
        .unwrap()
        .0;
    assert_eq!(
        SourceRevisionRepo::new(connection)
            .inputs(&case.0, &source.id.0)
            .unwrap(),
        vec![md.clone()]
    );
    let operations = evidence_access::structure_access::plan_registered_read_operations(
        connection,
        root,
        &reference,
        ByteRange::new(0, 2 * 1024 * 1024).unwrap(),
        &cancel,
    )
    .unwrap();
    operations.validate().unwrap();
    assert!(operations.operations.iter().any(|node| matches!(
        node.operation,
        domain::structure::ReadOperation::Interleave { .. }
    )));
    assert!(operations.operations.iter().any(|node| matches!(
        node.operation,
        domain::structure::ReadOperation::MapExtents { .. }
    )));
    let backing_sources = operations
        .operations
        .iter()
        .filter_map(|node| match &node.operation {
            domain::structure::ReadOperation::ReadBackingRange { backing, .. } => {
                Some(backing.capture.source.source_id.clone())
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        backing_sources,
        physical
            .iter()
            .map(|source| source.source_id.clone())
            .collect()
    );
    let mapping = plan_registered_block_mapping(
        connection,
        &reference,
        ByteRange::new(0, 2 * 1024 * 1024).unwrap(),
        &cancel,
    )
    .unwrap();
    let root_node = mapping
        .nodes
        .iter()
        .find(|node| node.id == mapping.root_id)
        .unwrap();
    assert!(matches!(root_node.mapping, NativeBlockMapping::Lvm(_)));
    assert_eq!(root_node.source, reference);
    let md_nodes = mapping
        .nodes
        .iter()
        .filter(|node| matches!(node.mapping, NativeBlockMapping::Md(_)))
        .collect::<Vec<_>>();
    assert_eq!(md_nodes.len(), 1);
    assert_eq!(md_nodes[0].source, md);
    let leaves = mapping
        .nodes
        .iter()
        .filter_map(|node| match &node.mapping {
            NativeBlockMapping::Backing { source, .. } => (source.source_kind
                == domain::DataSourceKind::Raw
                || source.source_kind == domain::DataSourceKind::E01)
                .then_some(source.source.source_id.clone()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        leaves,
        physical
            .iter()
            .map(|source| source.source_id.clone())
            .collect()
    );
    for node in &mapping.nodes {
        for dependency in &node.dependencies {
            let child = mapping
                .nodes
                .iter()
                .find(|child| child.id == dependency.child_id)
                .unwrap();
            assert_eq!(child.requested, dependency.source_range);
            assert_eq!(child.source, dependency.source);
        }
    }
    let control =
        source_db::open_registered_source_db_read_only(connection, root, &source.id).unwrap();
    let partitions = evidence_access::partition_query_service::PartitionQueryRepo::new(connection)
        .find_by_data_source(&source.id.0)
        .unwrap();
    let [partition] = partitions.as_slice() else {
        panic!("native fixture has one filesystem");
    };
    let file = FileRepo::new(&control)
        .find_by_partition_and_path(
            &source.id,
            usize::try_from(partition.partition_index).unwrap(),
            "evidence.bin",
        )
        .unwrap()
        .unwrap();
    let mut reader = file_service::open_file_content_by_id(&control, &file.id).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut bytes).unwrap();
    assert_eq!(bytes, expected);
    assert_eq!(
        hex::encode(Sha256::digest(&bytes)),
        hex::encode(Sha256::digest(expected))
    );
    let attempt = domain::structure::StructureAttemptRef {
        attempt_id: "registered-lvm-on-md".into(),
        owner: "native-range-test".into(),
    };
    let (receipt, stats) = super::registered_block_verification::verify_range(
        connection,
        root,
        &reference,
        ByteRange::new(0, plan.logical_size).unwrap(),
        true,
        attempt,
    );
    assert_eq!(receipt.dependency_revisions.len(), physical.len() + 2);
    assert!(receipt.dependency_revisions.contains(&md));
    for parent in physical {
        assert!(receipt.dependency_revisions.contains(parent));
    }
    let ancestor_bytes = physical
        .iter()
        .map(|parent| {
            SourceRevisionRepo::new(connection)
                .current(&parent.case_id, &parent.source_id)
                .unwrap()
                .1
                .logical_size
        })
        .sum::<u64>();
    assert_eq!(stats.verified_bytes, ancestor_bytes + plan.logical_size);
}
