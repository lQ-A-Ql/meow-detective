use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::{
    structure::{
        ByteRange, NativeReadContinuation, NativeReadPlanExpansion, NativeReadPlanRef,
        ReadOperation, ReadOperationNode, SourceRevisionRef,
    },
    CaseId, DataSourceId,
};
use evidence_access::file_service;
use evidence_access::storage_pools::discover_volumes_from_registered_sources;
use evidence_access::storage_pools::RegisteredPvInput;
use evidence_access::structure_access::expand_registered_read_operations;
use evidence_access::structure_access::plan_registered_block_mapping;
use evidence_access::structure_access::plan_registered_read_operations;
use evidence_access::structure_access::NativeBlockMapping;
use evidence_access::structure_access::NATIVE_OPERATION_PAGE_BYTES;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};
use source_reconstruction::cluster_service;

pub fn verify_registered_lvm_on_md(
    connection: &mut persistence_sqlite::CaseWriteSession,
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
    let source = cluster_service::materialize_lvm_volume_with_guard(
        connection,
        root,
        case,
        plan,
        std::slice::from_ref(&md),
        &cancel,
        None,
        None,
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
    let requested = ByteRange::new(0, 2 * 1024 * 1024).unwrap();
    let operations = expanded_operations(connection, root, &reference, requested);
    assert!(operations
        .iter()
        .any(|node| matches!(node.operation, ReadOperation::Interleave { .. })));
    assert!(operations
        .iter()
        .any(|node| matches!(node.operation, ReadOperation::MapExtents { .. })));
    let backing_sources = operations
        .iter()
        .filter_map(|node| match &node.operation {
            ReadOperation::ReadBackingRange { backing, .. } => Some((
                backing.capture.source.case_id.clone(),
                backing.capture.source.source_id.clone(),
                backing.capture.source.revision,
            )),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        backing_sources,
        physical
            .iter()
            .map(|source| (
                source.case_id.clone(),
                source.source_id.clone(),
                source.revision,
            ))
            .collect()
    );
    let mapping =
        plan_registered_block_mapping(connection, &reference, requested, &cancel).unwrap();
    let root_node = mapping
        .nodes
        .iter()
        .find(|node| node.id == mapping.root_id)
        .unwrap();
    let NativeBlockMapping::Lvm(lvm_mapping) = &root_node.mapping else {
        panic!("registered LVM source must retain its native mapping");
    };
    assert_eq!(root_node.source, reference);
    let md_nodes = mapping
        .nodes
        .iter()
        .filter(|node| matches!(node.mapping, NativeBlockMapping::Md(_)))
        .collect::<Vec<_>>();
    assert_eq!(md_nodes.len(), 1);
    assert_eq!(md_nodes[0].source, md);
    let NativeBlockMapping::Md(md_mapping) = &md_nodes[0].mapping else {
        unreachable!();
    };
    for operation in &operations {
        match &operation.operation {
            ReadOperation::MapExtents { mapping, .. } => match mapping.adapter_id.as_str() {
                "fs-lvm" => {
                    assert_eq!(mapping.mapping_sha256, lvm_mapping.mapping_sha256);
                    assert_eq!(mapping.view_id, lvm_mapping.view_id);
                }
                "fs-lvm/member" => {
                    assert_eq!(mapping.mapping_sha256, md_mapping.mapping_sha256);
                    assert!(md_mapping
                        .members
                        .iter()
                        .any(|member| member.layer_view_id == mapping.view_id));
                }
                adapter => panic!("unexpected extent mapping adapter {adapter}"),
            },
            ReadOperation::Interleave { mapping, .. } => {
                assert_eq!(mapping.mapping_sha256, md_mapping.mapping_sha256);
                assert_eq!(mapping.view_id, md_mapping.view_id);
            }
            _ => {}
        }
    }
    let leaves = mapping
        .nodes
        .iter()
        .filter_map(|node| match &node.mapping {
            NativeBlockMapping::Backing { source, .. } => (source.source_kind
                == domain::DataSourceKind::Raw
                || source.source_kind == domain::DataSourceKind::E01)
                .then_some((
                    source.source.case_id.clone(),
                    source.source.source_id.clone(),
                    source.source.revision,
                )),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(leaves, backing_sources);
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
        persistence_source::SourceReadSession::open_registered(connection, root, &source.id)
            .unwrap();
    let partitions = evidence_access::datasource_service::PartitionQueryRepo::new(&control)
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

fn expanded_operations(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
    requested: ByteRange,
) -> Vec<ReadOperationNode> {
    let cancel = AtomicBool::new(false);
    let selected =
        plan_registered_read_operations(connection, root, source, requested, &cancel).unwrap();
    selected.validate().unwrap();
    let [entry] = selected.operations.as_slice() else {
        panic!("large registered range must have one native entry");
    };
    let ReadOperation::NativeRange {
        capture,
        range,
        page_bytes,
        ..
    } = &entry.operation
    else {
        panic!("large registered range must expose native continuation");
    };
    assert_eq!(&capture.source, source);
    assert_eq!(*range, requested);
    assert_eq!(*page_bytes, NATIVE_OPERATION_PAGE_BYTES);
    let reference = NativeReadPlanRef::from_plan(&selected).unwrap();
    let mut continuation = Some(NativeReadContinuation {
        selected: reference.clone(),
        entry_operation_id: entry.id.clone(),
        next_start: requested.start(),
    });
    let mut position = requested.start();
    let mut operations = Vec::new();
    while let Some(cursor) = continuation {
        assert_eq!(cursor.next_start, position);
        let length = (requested.end() - position).min(NATIVE_OPERATION_PAGE_BYTES);
        let page = expand_registered_read_operations(
            connection, root, &selected, &cursor, length, &cancel,
        )
        .unwrap();
        let output_range = ByteRange::new(position, length).unwrap();
        NativeReadPlanExpansion {
            selected: reference.clone(),
            entry_operation_id: entry.id.clone(),
            output_range,
            continuation: page.continuation.clone(),
        }
        .validate(&selected, &page.plan)
        .unwrap();
        position = output_range.end();
        operations.extend(page.plan.operations);
        continuation = page.continuation;
    }
    assert_eq!(position, requested.end());
    operations
}
