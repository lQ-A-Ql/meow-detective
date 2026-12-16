use crate::{fixture, native, runs};
#[path = "../support/native_recovery_run.rs"]
mod execution;
#[path = "../support/native_recovery_fixture.rs"]
mod recovery_fixture;

use std::collections::BTreeSet;

use domain::{
    evidence_lineage::{EvidenceRef, SupportSemantics},
    structure::{ByteRange, NativeReadSelectionBranch, NativeVersion},
};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use structure_runtime::structure_runtime::NativeTraceOutcome;
use structure_runtime::structure_runtime::NativeTraceReader;

fn oracle() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/mdraid/oracle.bin"),
    )
    .unwrap()
}

#[test]
fn real_raid5_and_raid6_recoveries_publish_the_exact_joint_helpers_and_fixed_versions() {
    let original = oracle();
    for (profile, count, missing, branch) in [
        ("raid5-v11", 3, vec![0], NativeReadSelectionBranch::Xor),
        ("raid6-v12", 4, vec![0], NativeReadSelectionBranch::Raid6P),
        (
            "raid6-v12",
            4,
            vec![0, 2],
            NativeReadSelectionBranch::Raid6Q,
        ),
        (
            "raid6-v12",
            4,
            vec![0, 1],
            NativeReadSelectionBranch::Raid6Pq,
        ),
    ] {
        let mut native = recovery_fixture::md(profile, count, &missing);
        let range = ByteRange::new(17, 73).unwrap();
        let capture = native.capture();
        let result = execution::execute(&mut native.case, capture, range, &original[17..90]);
        let object = StorageObjectRepo::new(&native.case.connection)
            .version_for_source(&native.case.case_id.0, &native.source.id.0)
            .unwrap()
            .unwrap();
        let mut reader = NativeTraceReader::open(native.case.root.path(), &result.receipt)
            .unwrap()
            .unwrap();
        let mut selected = None;
        while let Some(page) = reader.next_page().unwrap() {
            for event in &page.records {
                if let NativeTraceOutcome::Succeeded { result } = &event.outcome {
                    if let Some(selection) = &result.selection {
                        if selection.branch == branch {
                            selected = Some(selection.clone());
                        }
                    }
                }
            }
        }
        let selected = selected.expect("actual native recovery branch");
        let expected_slots = selected
            .inputs
            .iter()
            .map(|input| input.slot.unwrap())
            .collect::<BTreeSet<_>>();
        assert!(expected_slots.iter().all(|slot| !missing.contains(slot)));
        let recovery_facts = result
            .facts
            .iter()
            .filter(|fact| {
                fact.definition().support_groups.iter().any(|group| {
                    matches!(group.semantics(), SupportSemantics::NativeRecovery { .. })
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(recovery_facts.len(), 1, "{profile} {missing:?}");
        let definition = recovery_facts[0].definition();
        assert_eq!(
            definition.payload["range"],
            serde_json::to_value(range).unwrap()
        );
        assert_eq!(
            definition.payload["selection"]["branch"],
            serde_json::to_value(branch).unwrap()
        );
        assert_eq!(definition.native_versions, object.native_versions);
        assert!(definition.fixed_inputs.contains(
            &EvidenceRef::object_version(&native.case.case_id.0, object.id.clone()).unwrap()
        ));
        let group = definition
            .support_groups
            .iter()
            .find(|group| matches!(group.semantics(), SupportSemantics::NativeRecovery { .. }))
            .unwrap();
        let SupportSemantics::NativeRecovery {
            algorithm,
            version_conditions,
        } = group.semantics()
        else {
            unreachable!()
        };
        assert_eq!(version_conditions, &[object.id]);
        assert!(!algorithm.parameters_sha256.is_empty());
        assert_eq!(
            group
                .members()
                .iter()
                .map(|member| member.slot().unwrap())
                .collect::<BTreeSet<_>>(),
            expected_slots
        );
        assert_eq!(group.required_inputs().len(), expected_slots.len());
        assert!(group
            .members()
            .iter()
            .all(|member| ["data", "p", "q"].contains(&member.role())));
        assert_eq!(group.scope().ranges().unwrap().covered_bytes(), 73);
        for member in group.members() {
            let child = result
                .facts
                .iter()
                .find(|fact| Some(fact.identity()) == member.evidence().assertion_identity())
                .unwrap();
            assert_eq!(
                child.definition().payload["range"],
                serde_json::to_value(range).unwrap()
            );
            assert!(definition.fixed_inputs.contains(member.evidence()));
        }
        assert_eq!(
            result.receipt.dependency_revisions.len(),
            native.parents.len() + 1
        );
        assert_eq!(result.receipt.ranges.target_size(), native.size);
        let control = persistence_source::control::open_registered_source_db_read_only(
            &native.case.connection,
            native.case.root.path(),
            &native.source.id,
        )
        .unwrap();
        assert_eq!(
            persistence_source::repositories::FileRepo::new(&control)
                .count_by_data_source(&native.source.id)
                .unwrap(),
            0
        );
        drop(control);
        let assertion = EvidenceRef::assertion(recovery_facts[0].identity().clone()).unwrap();
        let repository = EvidenceLineageRepo::new(&native.case.connection);
        assert!(repository.availability(&assertion).unwrap().is_available());
        let parent = &native.parents[0];
        let revisions = SourceRevisionRepo::new(&native.case.connection);
        let (_, mut content) = revisions
            .current(&parent.case_id, &parent.source_id)
            .unwrap();
        content.metadata_identity = Some("replacement-parent-metadata".into());
        revisions
            .bind(&parent.case_id, &parent.source_id, &content, true)
            .unwrap();
        assert!(!repository.availability(&assertion).unwrap().is_available());
        assert_eq!(
            repository
                .version(
                    &native.case.case_id.0,
                    recovery_facts[0].identity().version_id()
                )
                .unwrap()
                .unwrap()
                .version,
            *recovery_facts[0]
        );
    }
}

#[test]
fn real_direct_and_replica_reads_keep_the_actual_content_selection() {
    let original = oracle();
    for (profile, count, replicated) in [("raid5-v11", 3, false), ("raid1-v10", 2, true)] {
        let mut native = recovery_fixture::md(profile, count, &[]);
        let capture = native.capture();
        let result = execution::execute(
            &mut native.case,
            capture,
            ByteRange::new(17, 73).unwrap(),
            &original[17..90],
        );
        let groups = result
            .facts
            .iter()
            .flat_map(|fact| &fact.definition().support_groups)
            .collect::<Vec<_>>();
        assert!(!groups
            .iter()
            .any(|group| matches!(group.semantics(), SupportSemantics::NativeRecovery { .. })));
        let replicas = groups
            .iter()
            .filter(|group| matches!(group.semantics(), SupportSemantics::SelectedReplica { .. }))
            .collect::<Vec<_>>();
        if replicated {
            assert_eq!(replicas.len(), 1);
            assert_eq!(replicas[0].members().len(), 2);
            assert_eq!(replicas[0].required_inputs().len(), 1);
            assert!(replicas[0]
                .members()
                .iter()
                .all(|member| member.role() == "replica"));
            let SupportSemantics::SelectedReplica { selected, .. } = replicas[0].semantics() else {
                unreachable!()
            };
            let selected_sources = required_sources(&result.facts, selected);
            assert_eq!(selected_sources.len(), 1);
            let unselected = native
                .parents
                .iter()
                .find(|parent| !selected_sources.contains(&parent.source_id))
                .unwrap();
            let revisions = SourceRevisionRepo::new(&native.case.connection);
            let (_, mut content) = revisions
                .current(&unselected.case_id, &unselected.source_id)
                .unwrap();
            content.metadata_identity = Some("replaced-unselected-replica".into());
            revisions
                .bind(&unselected.case_id, &unselected.source_id, &content, true)
                .unwrap();
            let fact = result
                .facts
                .iter()
                .find(|fact| fact.definition().support_groups.contains(replicas[0]))
                .unwrap();
            let reference = EvidenceRef::assertion(fact.identity().clone()).unwrap();
            assert!(EvidenceLineageRepo::new(&native.case.connection)
                .availability(&reference)
                .unwrap()
                .is_available());
        } else {
            assert!(replicas.is_empty());
            assert!(groups.iter().any(|group| group
                .members()
                .iter()
                .any(|member| member.role() == "direct")));
        }
    }
}

fn required_sources(
    facts: &[domain::evidence_lineage::AssertionSemanticVersion],
    reference: &EvidenceRef,
) -> BTreeSet<String> {
    let mut pending = vec![reference.clone()];
    let mut sources = BTreeSet::new();
    while let Some(reference) = pending.pop() {
        if let Some(source) = reference.source() {
            sources.insert(source.source_id.clone());
        }
        if let Some(identity) = reference.assertion_identity() {
            let fact = facts
                .iter()
                .find(|fact| fact.identity() == identity)
                .unwrap();
            pending.extend(
                fact.definition()
                    .support_groups
                    .iter()
                    .flat_map(|group| group.required_inputs())
                    .cloned(),
            );
        }
    }
    sources
}

#[test]
fn cross_pv_md_and_lvm_facts_retain_mapping_versions_and_all_original_ranges() {
    for build in [native::NativeDerived::md, native::NativeDerived::lv] {
        let mut native = build();
        let range = if native.source.kind == domain::DataSourceKind::MdRaid {
            ByteRange::new(14_671_871, 16_386).unwrap()
        } else {
            ByteRange::new(63 * 1024 * 1024 - 4093, 8177).unwrap()
        };
        let mut raw = evidence_access::source_runtime::open_factory_with_cancel(
            &native.source.source_path,
            &native.source.kind,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
        .open_reader()
        .unwrap();
        use std::io::{Read, Seek, SeekFrom};
        raw.seek(SeekFrom::Start(range.start())).unwrap();
        let mut expected = vec![0; range.length() as usize];
        raw.read_exact(&mut expected).unwrap();
        drop(raw);
        let capture = native.capture();
        let result = execution::execute(&mut native.case, capture, range, &expected);
        let versions = result
            .facts
            .iter()
            .flat_map(|fact| &fact.definition().native_versions)
            .collect::<Vec<_>>();
        assert!(versions
            .iter()
            .any(|version| matches!(version, NativeVersion::LvmCommitted { .. })));
        if native.source.kind == domain::DataSourceKind::MdRaid {
            assert!(versions
                .iter()
                .any(|version| matches!(version, NativeVersion::Md { .. })));
        }
        let originals = result
            .facts
            .iter()
            .flat_map(|fact| &fact.definition().support_groups)
            .flat_map(|group| group.members())
            .filter_map(|member| member.evidence().source())
            .map(|source| source.source_id.clone())
            .collect::<BTreeSet<_>>();
        assert_eq!(
            originals,
            native
                .parents
                .iter()
                .map(|source| source.source_id.clone())
                .collect()
        );
    }
}

#[test]
fn real_thin_hole_has_native_metadata_support_and_preserves_unmapped_zero_semantics() {
    let mut native = recovery_fixture::thin();
    let range = ByteRange::new(4 * 65536 - 4096, 8192).unwrap();
    let mut expected = oracle()[4 * 65536 - 4096..4 * 65536].to_vec();
    expected.extend_from_slice(&[0; 4096]);
    let capture = native.capture();
    let result = execution::execute(&mut native.case, capture, range, &expected);
    let holes = result
        .facts
        .iter()
        .filter(|fact| !fact.definition().payload["nativeZero"].is_null())
        .collect::<Vec<_>>();
    assert!(!holes.is_empty());
    for hole in holes {
        let definition = hole.definition();
        assert_eq!(
            definition.payload["nativeZero"]["reason"],
            "unmapped_thin_block"
        );
        assert_eq!(
            definition.payload["nativeZero"]["evidenceSha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        assert!(!definition.native_versions.is_empty());
        assert!(definition
            .support_groups
            .iter()
            .flat_map(|group| group.members())
            .any(|member| member.role() == "mapping-metadata"
                && member.evidence().object_version_id().is_some()));
    }
    assert!(result.facts.iter().any(|fact| fact
        .definition()
        .support_groups
        .iter()
        .flat_map(|group| group.members())
        .any(|member| member.role() == "metadata")));
    let parent = &native.parents[0];
    let revisions = SourceRevisionRepo::new(&native.case.connection);
    let (_, mut content) = revisions
        .current(&parent.case_id, &parent.source_id)
        .unwrap();
    content.metadata_identity = Some("new-thin-metadata".into());
    revisions
        .bind(&parent.case_id, &parent.source_id, &content, true)
        .unwrap();
    let mapping = evidence_access::structure_access::plan_registered_read_operations(
        &native.case.connection,
        native.case.root.path(),
        &native.capture().source,
        range,
        &std::sync::atomic::AtomicBool::new(false),
    );
    assert!(mapping.is_err());
}
