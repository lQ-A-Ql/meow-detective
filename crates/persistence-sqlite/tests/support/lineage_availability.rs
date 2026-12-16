use super::*;

#[test]
fn observations_and_unselected_replicas_do_not_invalidate_independent_content() {
    let fixture = Fixture::new();
    let alternate = SourceRevisionRepo::new(&fixture.connection)
        .current("case-a", "alternate-a")
        .unwrap()
        .0;
    let subject = EvidenceRef::source_revision(alternate).unwrap();
    let observer = fact(
        "observer",
        subject.clone(),
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    fixture
        .repo()
        .publish(&publication(
            &observer,
            LineageRelationKind::Observation,
            HeadExpectation::Absent,
        ))
        .unwrap();
    SourceRevisionRepo::new(&fixture.connection)
        .bind("case-a", "parent-a", &content(b"changed observation"), true)
        .unwrap();
    assert!(fixture
        .repo()
        .availability(&EvidenceRef::assertion(observer.identity().clone()).unwrap())
        .unwrap()
        .is_available());
    assert!(fixture
        .repo()
        .availability(&subject)
        .unwrap()
        .is_available());
}

#[test]
fn native_mapping_and_version_changes_preserve_history_and_report_the_exact_gap() {
    for native in [
        NativeVersion::Md {
            metadata_version: domain::structure::MdMetadataVersion::V1_2,
            events: 1,
        },
        NativeVersion::LvmCommitted {
            vg_uuid: "actual-vg".into(),
            seqno: 2,
        },
        NativeVersion::Btrfs {
            fsid: "actual-fsid".into(),
            generation: 3,
            device_count: 2,
            mapping_sha256: "c".repeat(64),
        },
        NativeVersion::CephRbd {
            image_id: "actual-image".into(),
            pool_id: 1,
            snapshot_id: None,
            lineage_sha256: "d".repeat(64),
        },
    ] {
        let fixture = Fixture::new();
        let initial = candidate_object_version(&fixture);
        let original = StorageObjectRepo::new(&fixture.connection)
            .version_by_id("case-a", &initial.object_version_id().unwrap().0)
            .unwrap()
            .unwrap();
        let original = StorageObjectVersion::new(
            original.native_object_id.clone(),
            original.acquisition_ids.clone(),
            "source-a".into(),
            "source-a".into(),
            original.adapter_version.clone(),
            original.policy_version.clone(),
            original.mapping_sha256.clone(),
            vec![fixture.facts.parent.clone()],
            original.native_versions.clone(),
            original.consistency,
            StorageObjectVersionKind::DerivedOutput,
        )
        .unwrap();
        StorageObjectRepo::new(&fixture.connection)
            .bind_version("case-a", &original)
            .unwrap();
        let initial = EvidenceRef::object_version("case-a", original.id.clone()).unwrap();
        let mut next = StorageObjectVersion::new(
            original.native_object_id.clone(),
            original.acquisition_ids.clone(),
            original.owner_source_id.clone(),
            original.derived_source_id.clone(),
            original.adapter_version.clone(),
            original.policy_version.clone(),
            original.mapping_sha256.clone(),
            original.parent_source_revisions.clone(),
            vec![native],
            original.consistency,
            StorageObjectVersionKind::DerivedOutput,
        )
        .unwrap();
        StorageObjectRepo::new(&fixture.connection)
            .bind_version("case-a", &next)
            .unwrap();
        let (_, current) = SourceRevisionRepo::new(&fixture.connection)
            .current("case-a", "source-a")
            .unwrap();
        let current = SourceRevisionContent::derived(
            current.acquisition_id,
            current.logical_size,
            next.id.0.clone(),
        );
        SourceRevisionRepo::new(&fixture.connection)
            .bind("case-a", "source-a", &current, true)
            .unwrap();
        let availability = fixture
            .repo()
            .availability_with(&initial, |check| match check {
                domain::evidence_lineage::AvailabilityCheck::ObjectVersion(version, source)
                    if source.metadata_identity.as_deref() != Some(version.id.0.as_str()) =>
                {
                    Some(UnavailableReason::NativeVersionChanged)
                }
                _ => None,
            })
            .unwrap();
        assert!(availability
            .gaps()
            .iter()
            .any(|gap| gap.reason() == UnavailableReason::NativeVersionChanged));
        assert_eq!(
            StorageObjectRepo::new(&fixture.connection)
                .version_by_id("case-a", &original.id.0)
                .unwrap(),
            Some(original)
        );
        next.mapping_sha256 = "e".repeat(64);
        lineage_fixtures::try_replace_object_mapping(
            &fixture.connection,
            &next.id.0,
            &next.mapping_sha256,
        )
        .unwrap_err();
    }
}

#[test]
fn installed_evaluator_changes_propagate_only_through_required_assertion_inputs() {
    let fixture = Fixture::new();
    let upstream = fixture.facts.fact("parser-result", Confidence::Candidate);
    fixture.publish(&upstream);
    let upstream_ref = EvidenceRef::assertion(upstream.identity().clone()).unwrap();
    let downstream = fact(
        "consumer",
        EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
        vec![upstream_ref.clone()],
        Confidence::Candidate,
    );
    fixture.publish(&downstream);
    for reason in [
        UnavailableReason::ParserChanged,
        UnavailableReason::PolicyChanged,
    ] {
        let availability = fixture
            .repo()
            .availability_with(
                &EvidenceRef::assertion(downstream.identity().clone()).unwrap(),
                |check| match check {
                    domain::evidence_lineage::AvailabilityCheck::Assertion(fact) => {
                        (fact.logical_key == "parser-result").then_some(reason)
                    }
                    _ => None,
                },
            )
            .unwrap();
        assert_eq!(availability.gaps().len(), 1);
        assert_eq!(availability.gaps()[0].subject(), &upstream_ref);
        assert_eq!(availability.gaps()[0].reason(), reason);
        assert_eq!(
            fixture
                .repo()
                .version("case-a", upstream.identity().version_id())
                .unwrap()
                .unwrap()
                .version,
            upstream
        );
    }
}

#[test]
fn unlinked_legacy_outputs_remain_unlinked_without_creating_history() {
    let mut fixture = Fixture::new();
    let owner = running(&fixture.connection, "legacy-generation");
    let subject = ActivitySubject::Source {
        capture: SourceCaptureRef::new(
            fixture.facts.source.clone(),
            content(b"source").acquisition_id,
        )
        .unwrap(),
    };
    let (receipt, _) = metadata_receipt(&mut fixture, &owner, subject);
    let generation = ReceiptRef::from_snapshot(&receipt)
        .unwrap()
        .generation()
        .clone();
    fixture
        .repo()
        .record_receipt(&ReceiptRef::from_snapshot(&receipt).unwrap())
        .unwrap();
    let before = count(&fixture.connection, LineageRows::AssertionVersions);
    let runs = count(&fixture.connection, LineageRows::StructureRuns);
    for subject in [
        EvidenceRef::file(
            generation.clone(),
            domain::FileEntryId("legacy-local".into()),
        )
        .unwrap(),
        EvidenceRef::artifact(
            generation.clone(),
            domain::ArtifactId("legacy-local".into()),
        )
        .unwrap(),
        EvidenceRef::timeline(
            generation.clone(),
            domain::TimelineEventId("legacy-local".into()),
        )
        .unwrap(),
        EvidenceRef::report(generation.clone(), "legacy-local").unwrap(),
    ] {
        let availability = fixture.repo().availability(&subject).unwrap();
        assert!(availability
            .gaps()
            .iter()
            .any(|gap| gap.reason() == UnavailableReason::Unlinked));
        assert!(fixture
            .repo()
            .reference("case-a", &subject.canonical_id().unwrap())
            .unwrap()
            .is_none());
    }
    assert_eq!(
        before,
        count(&fixture.connection, LineageRows::AssertionVersions)
    );
    assert_eq!(runs, count(&fixture.connection, LineageRows::StructureRuns));
}

#[test]
fn missing_and_misbound_receipts_have_distinct_current_availability_reasons() {
    let mut fixture = Fixture::new();
    let owner = running(&fixture.connection, "receipt-availability");
    let subject = ActivitySubject::Source {
        capture: SourceCaptureRef::new(fixture.facts.source.clone(), content(b"x").acquisition_id)
            .unwrap(),
    };
    let (receipt, _) = metadata_receipt(&mut fixture, &owner, subject);
    let valid = ReceiptRef::from_snapshot(&receipt).unwrap();
    fixture.repo().record_receipt(&valid).unwrap();
    let changed = ReceiptRef::new(
        valid.kind(),
        GenerationRef::new(fixture.facts.source.clone(), "other-generation").unwrap(),
        valid.id(),
    )
    .unwrap();
    let missing = ReceiptRef::new(
        valid.kind(),
        valid.generation().clone(),
        "absent-native-receipt",
    )
    .unwrap();
    for (reference, reason) in [
        (changed, UnavailableReason::ReceiptMismatch),
        (missing, UnavailableReason::ReceiptMissing),
    ] {
        let availability = fixture
            .repo()
            .availability(&EvidenceRef::receipt(reference).unwrap())
            .unwrap();
        assert_eq!(availability.gaps().len(), 1);
        assert_eq!(availability.gaps()[0].reason(), reason);
    }
}

#[test]
fn output_assertions_are_validated_before_required_input_availability_is_reported() {
    let mut fixture = Fixture::new();
    let owner = running(&fixture.connection, "output-availability");
    let subject = ActivitySubject::Source {
        capture: SourceCaptureRef::new(fixture.facts.source.clone(), content(b"x").acquisition_id)
            .unwrap(),
    };
    let (receipt, _) = metadata_receipt(&mut fixture, &owner, subject);
    let receipt_ref = ReceiptRef::from_snapshot(&receipt).unwrap();
    fixture.repo().record_receipt(&receipt_ref).unwrap();
    let subject = EvidenceRef::finding(receipt_ref.generation().clone(), "actual-output").unwrap();
    let version = fact(
        "output-dependency",
        subject.clone(),
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    fixture.publish(&version);
    assert!(fixture
        .repo()
        .availability(&subject)
        .unwrap()
        .is_available());
    SourceRevisionRepo::new(&fixture.connection)
        .bind(
            "case-a",
            "parent-a",
            &content(b"changed required input"),
            true,
        )
        .unwrap();
    let availability = fixture.repo().availability(&subject).unwrap();
    assert_eq!(availability.gaps().len(), 1);
    assert_eq!(
        availability.gaps()[0].subject(),
        &EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()
    );
    assert_eq!(
        availability.gaps()[0].reason(),
        UnavailableReason::RevisionChanged
    );
    assert_eq!(
        lineage_fixtures::corrupt_version_body(
            &fixture.connection,
            version.identity().case_id(),
            version.identity().version_id(),
            true,
        )
        .unwrap(),
        1
    );
    assert!(fixture.repo().availability(&subject).is_err());
}
