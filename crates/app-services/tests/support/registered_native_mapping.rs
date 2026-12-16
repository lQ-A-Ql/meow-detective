use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use domain::structure::{ByteRange, SourceRevisionRef, StorageObjectVersion};
use evidence_access::structure_access::{
    plan_registered_lvm_mapping, plan_registered_md_mapping, LvmMappedSpan, LvmMappedTarget,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};

pub fn assert_lvm_mapping(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    version: &StorageObjectVersion,
    source: &SourceRevisionRef,
    descriptor: &std::path::Path,
) {
    let cancel = AtomicBool::new(false);
    let plan = evidence_access::storage_pools::read_lvm_descriptor(descriptor).unwrap();
    let full = ByteRange::new(0, plan.logical_size).unwrap();
    let mapping = plan_registered_lvm_mapping(connection, source, full, &cancel).unwrap();
    let view_id = mapping.view_id.clone();
    assert_eq!(mapping.mapping_sha256, version.mapping_sha256);
    assert_eq!(mapping.spans.len(), 2);
    assert_eq!(
        mapped_sources(&mapping.spans),
        version
            .parent_source_revisions
            .iter()
            .map(source_key)
            .collect()
    );
    let mut actual = Sha256::new();
    for span in &mapping.spans {
        assert!(!span.lv_path.is_empty());
        assert_eq!(span.lv_path[0].lv_uuid, plan.lv_uuid);
        actual.update(read_span(connection, span));
    }
    let expected = "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586";
    assert_eq!(hex::encode(actual.finalize()), expected);
    let boundary = mapping.spans[1].logical_range.start();
    let partial = ByteRange::new(boundary - 73, 257).unwrap();
    let mapping = plan_registered_lvm_mapping(connection, source, partial, &cancel).unwrap();
    assert_eq!(mapping.view_id, view_id);
    assert_eq!(mapping.spans.len(), 2);
    assert_eq!(mapping.spans[0].logical_range.length(), 73);
    assert_eq!(mapping.spans[1].logical_range.length(), 184);
    let actual = mapping
        .spans
        .iter()
        .flat_map(|span| read_span(connection, span))
        .collect::<Vec<_>>();
    let mut reader = evidence_access::storage_pools::open_lvm_reader(&plan, &cancel).unwrap();
    reader.seek(SeekFrom::Start(partial.start())).unwrap();
    let mut expected = vec![0; partial.length() as usize];
    reader.read_exact(&mut expected).unwrap();
    assert_eq!(actual, expected);
    assert!(plan_registered_lvm_mapping(
        connection,
        source,
        ByteRange::new(plan.logical_size, 1).unwrap(),
        &cancel
    )
    .is_err());
    assert!(
        plan_registered_lvm_mapping(connection, source, partial, &AtomicBool::new(true)).is_err()
    );
    let mut changed_version = plan.clone();
    changed_version.vg_seqno = changed_version.vg_seqno.checked_add(1).unwrap();
    assert!(matches!(
        evidence_access::storage_pools::open_lvm_reader(&changed_version, &cancel),
        Err(evidence_access::storage_pools::LvmPlanError::SourceContentChanged)
    ));
    assert!(matches!(
        evidence_access::storage_pools::plan_lvm_range(&changed_version, partial, &cancel),
        Err(evidence_access::storage_pools::LvmRangePlanError::Plan(
            evidence_access::storage_pools::LvmPlanError::SourceContentChanged
        ))
    ));
}

pub fn assert_md_mapping(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    version: &StorageObjectVersion,
    source: &SourceRevisionRef,
    plan: &evidence_access::storage_pools::MdRaidArrayPlan,
    expected_sources_per_member: usize,
) -> String {
    let cancel = AtomicBool::new(false);
    let mut reader = evidence_access::storage_pools::open_mdraid_reader(plan, &cancel).unwrap();
    let size = reader.logical_size();
    let mut actual = Sha256::new();
    let mut all_sources = BTreeSet::new();
    let mut member_sources = BTreeMap::<u32, BTreeSet<_>>::new();
    let mut member_views = BTreeMap::new();
    let mut view_id = None;
    let mut position = 0;
    while position < size {
        let requested = ByteRange::new(position, (size - position).min(4 * 1024 * 1024)).unwrap();
        let mapping = plan_registered_md_mapping(connection, source, requested, &cancel).unwrap();
        if let Some(previous) = view_id.replace(mapping.view_id.clone()) {
            assert_eq!(previous, mapping.view_id);
        }
        assert_eq!(mapping.mapping_sha256, version.mapping_sha256);
        assert_eq!(mapping.native.logical_size, size);
        all_sources.extend(
            mapping
                .members
                .iter()
                .flat_map(|member| mapped_sources(&member.spans)),
        );
        hash_md_page(connection, &mapping, &mut actual);
        for member in &mapping.members {
            member_sources
                .entry(member.slot)
                .or_default()
                .extend(mapped_sources(&member.spans));
            if let Some(previous) = member_views.insert(member.slot, member.layer_view_id.clone()) {
                assert_eq!(previous, member.layer_view_id);
            }
            let native_member = plan
                .members
                .iter()
                .find(|input| input.superblock.slot_index() == Some(member.slot))
                .unwrap();
            let is_lvm = matches!(
                native_member.origin,
                evidence_access::storage_pools::MdRaidMemberOrigin::Lvm { .. }
            );
            assert!(member
                .spans
                .iter()
                .all(|span| span.lv_path.is_empty() != is_lvm));
        }
        position = requested.end();
    }
    assert_eq!(
        all_sources,
        version
            .parent_source_revisions
            .iter()
            .map(source_key)
            .collect()
    );
    assert_eq!(member_sources.len(), plan.members.len());
    assert!(member_sources
        .values()
        .all(|sources| sources.len() == expected_sources_per_member));
    let mut expected = Sha256::new();
    let mut bytes = vec![0; 64 * 1024];
    while let count @ 1.. = reader.read(&mut bytes).unwrap() {
        expected.update(&bytes[..count]);
    }
    let actual = actual.finalize();
    assert_eq!(actual, expected.finalize());
    assert!(plan_registered_md_mapping(
        connection,
        source,
        ByteRange::new(size, 1).unwrap(),
        &cancel
    )
    .is_err());
    assert!(plan_registered_md_mapping(
        connection,
        source,
        ByteRange::new(0, 4096).unwrap(),
        &AtomicBool::new(true)
    )
    .is_err());
    hex::encode(actual)
}

fn hash_md_page(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    mapping: &evidence_access::structure_access::RegisteredMdMapping,
    actual: &mut Sha256,
) {
    for step in &mapping.native.steps {
        let fs_lvm::mdraid::MdReadOperation::Direct { input } = &step.operation else {
            panic!("RAID0 fixture must use native direct operations");
        };
        let member = mapping
            .members
            .iter()
            .find(|member| {
                member.slot == input.slot
                    && member.requested.start() <= input.source_offset
                    && member.requested.end() >= input.source_offset + input.length
            })
            .unwrap();
        let input_end = input.source_offset + input.length;
        let mut position = input.source_offset;
        for span in &member.spans {
            let start = input.source_offset.max(span.logical_range.start());
            let end = input_end.min(span.logical_range.end());
            if start < end {
                assert_eq!(start, position);
                actual.update(read_span_selection(
                    connection,
                    span,
                    ByteRange::new(start, end - start).unwrap(),
                ));
                position = end;
            }
        }
        assert_eq!(position, input_end);
    }
}

fn source_key(source: &SourceRevisionRef) -> (String, String, u64) {
    (
        source.case_id.clone(),
        source.source_id.clone(),
        source.revision,
    )
}

fn mapped_sources(spans: &[LvmMappedSpan]) -> BTreeSet<(String, String, u64)> {
    spans
        .iter()
        .filter_map(|span| match &span.target {
            LvmMappedTarget::PhysicalVolume { source, .. } => Some(source_key(&source.source)),
            LvmMappedTarget::NativeZero { .. } => None,
        })
        .collect()
}

fn read_span(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    span: &LvmMappedSpan,
) -> Vec<u8> {
    read_span_selection(connection, span, span.logical_range)
}

fn read_span_selection(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    span: &LvmMappedSpan,
    requested: ByteRange,
) -> Vec<u8> {
    let LvmMappedTarget::PhysicalVolume {
        source,
        source_range,
        ..
    } = &span.target
    else {
        panic!("linear native fixture must retain physical ranges");
    };
    assert!(
        requested.start() >= span.logical_range.start()
            && requested.end() <= span.logical_range.end()
    );
    SourceRevisionRepo::new(connection)
        .require_current(&source.source)
        .unwrap();
    source_range.validate(source.logical_size).unwrap();
    let path = DataSourceRepo::new(connection)
        .source_path(&domain::DataSourceId(source.source.source_id.clone()))
        .unwrap();
    let mut reader = File::open(path).unwrap();
    reader
        .seek(SeekFrom::Start(
            source_range.start() + requested.start() - span.logical_range.start(),
        ))
        .unwrap();
    let mut bytes = vec![0; requested.length() as usize];
    reader.read_exact(&mut bytes).unwrap();
    bytes
}
