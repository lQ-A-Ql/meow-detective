use std::collections::BTreeSet;

use domain::evidence_lineage::{
    AssertionDefinition, AssertionSemanticVersion, AvailabilityGap, Confidence,
    EvidenceAvailability, EvidenceKind, EvidenceLineageError, EvidenceRef, EvidenceScope,
    ExecutionEvidenceLink, GenerationRef, LineageBudget, LineageCursor, LineageDirection,
    LineageFrontier, LineageQuery, LineageQueryOptions, LineageRelationKind, LineageSnapshot,
    ReceiptKind, ReceiptRef, SupportGroup, SupportMember, SupportSemantics, UnavailableReason,
    VerificationClaim, VerificationKind,
};
use domain::structure::{
    canonical_identity_digest, AcquisitionId, ByteCoverage, ByteRange, ByteRangeSet,
    CoverageContext, NamespaceCoverage, NamespacePage, NamespacePageEnd, NativeAlgorithmRef,
    NativeObjectId, NativeObservation, NativeVersion, ObjectVersionId, ObservationId,
    ObservationIndex, ObservationLocation, ReadVerification, RevisionConsistency,
    SnapshotAnalysisReceipt, SourceRevisionRef, StorageObjectVersion, StorageObjectVersionKind,
    StructureAttemptRef, TargetCoverage, VerificationReceipt, VersionBoundary,
};
use domain::{ArtifactId, FileEntryId, TimelineEventId};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};

#[test]
fn assertion_identity_and_content_digest_preserve_the_canonical_domains() {
    let version = fact();
    assert_eq!(
        version.identity().version_id(),
        domain::structure::canonical_identity(
            "evidence-assertion-version-v1",
            version.definition(),
        )
        .unwrap(),
    );
    assert_eq!(
        version.content_sha256(),
        canonical_identity_digest("evidence-assertion-content-v1", version.definition()).unwrap(),
    );
    round_trip(&version);
}

#[test]
fn references_round_trip_with_existing_typed_identities() {
    let observation = ObservationId("observation-v2-retained-identity".into());
    let object = ObjectVersionId("object-version-v2-retained-identity".into());
    let assertion = fact();
    let receipt = claim().receipt().clone();
    let references = [
        source("source-a", 1),
        EvidenceRef::observation(revision("source-a", 1), observation.clone()).unwrap(),
        EvidenceRef::object_version("case-a", object.clone()).unwrap(),
        file("source-a", 1, "catalog-a"),
        EvidenceRef::artifact(generation("analysis-a"), ArtifactId("local-a".into())).unwrap(),
        EvidenceRef::timeline(generation("timeline-a"), TimelineEventId("local-a".into())).unwrap(),
        EvidenceRef::finding(generation("analysis-a"), "finding-a").unwrap(),
        EvidenceRef::report(generation("report-a"), "report-a").unwrap(),
        EvidenceRef::receipt(receipt.clone()).unwrap(),
        EvidenceRef::assertion(assertion.identity().clone()).unwrap(),
        EvidenceRef::target(generation("catalog-a"), "target-a").unwrap(),
    ];
    let mut identities = BTreeSet::new();
    for reference in &references {
        reference.validate().unwrap();
        let expected = domain::structure::canonical_identity("evidence-ref-v1", reference).unwrap();
        assert_eq!(reference.canonical_id().unwrap(), expected);
        let restored: EvidenceRef =
            serde_json::from_value(serde_json::to_value(reference).unwrap()).unwrap();
        assert_eq!(restored.canonical_id().unwrap(), expected);
        assert_eq!(reference.clone().canonical_id().unwrap(), expected);
        round_trip(reference);
        assert!(identities.insert(reference.canonical_id().unwrap()));
    }
    assert_eq!(references[1].observation_id(), Some(&observation));
    assert_eq!(references[2].object_version_id(), Some(&object));
    assert_eq!(references[8].receipt_ref(), Some(&receipt));
    assert_eq!(
        references[9].assertion_identity(),
        Some(assertion.identity())
    );
}

#[test]
fn local_ids_are_bound_to_kind_case_revision_source_and_generation() {
    let original = file("source-a", 1, "catalog-a");
    let variants = [
        file("source-b", 1, "catalog-a"),
        file("source-a", 2, "catalog-a"),
        file("source-a", 1, "catalog-b"),
        EvidenceRef::artifact(generation("catalog-a"), ArtifactId("local-a".into())).unwrap(),
        EvidenceRef::timeline(generation("catalog-a"), TimelineEventId("local-a".into())).unwrap(),
        EvidenceRef::file(
            GenerationRef::new(
                SourceRevisionRef {
                    case_id: "case-b".into(),
                    ..revision("source-a", 1)
                },
                "catalog-a",
            )
            .unwrap(),
            FileEntryId("local-a".into()),
        )
        .unwrap(),
    ];
    for variant in variants {
        assert_ne!(
            original.canonical_id().unwrap(),
            variant.canonical_id().unwrap()
        );
    }
    assert_eq!(original.kind(), EvidenceKind::File);
    assert_eq!(original.local_id(), Some("local-a"));
    assert_eq!(original.source(), Some(&revision("source-a", 1)));
}

#[test]
fn source_revisions_preserve_the_full_unsigned_integer_range() {
    let first = source("source-a", 9_007_199_254_740_992);
    let second = source("source-a", 9_007_199_254_740_993);
    assert_ne!(
        first.canonical_id().unwrap(),
        second.canonical_id().unwrap()
    );
    round_trip(&source("source-a", u64::MAX));
    let mut value = serde_json::to_value(first).unwrap();
    for invalid in [json!(0), json!(1.0), json!(-1)] {
        value["sourceRevision"]["revision"] = invalid;
        assert!(serde_json::from_value::<EvidenceRef>(value.clone()).is_err());
    }
}

#[test]
fn references_reject_unknown_fields_at_every_nested_boundary() {
    let original = file("source-a", 1, "catalog-a");
    for path in ["", "/generation", "/generation/sourceRevision"] {
        rejects_unknown(&original, path);
    }
    let original = source("source-a", 1);
    rejects_unknown(&original, "/sourceRevision");
    let mut value = serde_json::to_value(&original).unwrap();
    value["kind"] = json!("unknown_evidence");
    assert!(serde_json::from_value::<EvidenceRef>(value).is_err());
    let mut value = serde_json::to_value(file("source-a", 1, "catalog-a")).unwrap();
    value.as_object_mut().unwrap().remove("generation");
    assert!(serde_json::from_value::<EvidenceRef>(value).is_err());
}

#[test]
fn constructors_reject_empty_control_whitespace_and_unregistered_references() {
    for invalid in ["", " ", " source-a", "source-a ", "source\n"] {
        assert!(EvidenceRef::source_revision(revision(invalid, 1)).is_err());
        assert!(GenerationRef::new(revision("source-a", 1), invalid).is_err());
        assert!(EvidenceRef::file(generation("catalog-a"), FileEntryId(invalid.into())).is_err());
        assert!(
            EvidenceRef::observation(revision("source-a", 1), ObservationId(invalid.into()))
                .is_err()
        );
        assert!(EvidenceRef::object_version("case-a", ObjectVersionId(invalid.into())).is_err());
    }
    assert!(matches!(
        EvidenceRef::source_revision(revision("source-a", 0)),
        Err(EvidenceLineageError::UnregisteredRevision)
    ));
}

#[test]
fn native_version_fields_remain_existing_native_identities() {
    let original = fact();
    round_trip(&original);
    for version in [
        NativeVersion::LvmLabel,
        NativeVersion::LvmCommitted {
            vg_uuid: "vg-a".into(),
            seqno: u64::MAX,
        },
        NativeVersion::CephRbd {
            image_id: "rbd-a".into(),
            pool_id: 1,
            snapshot_id: Some(7),
            lineage_sha256: digest("lineage"),
        },
        NativeVersion::CephFs {
            filesystem_id: 1,
            fsmap_epoch: 2,
            mdsmap_epoch: 3,
            namespace_input_sha256: digest("namespace"),
            journal_boundary_sha256: None,
        },
    ] {
        let mut definition = original.definition().clone();
        definition.native_versions = vec![version];
        let fact = AssertionSemanticVersion::new(definition).unwrap();
        rejects_unknown(&fact, "/definition/nativeVersions/0");
        round_trip(&fact);
    }
}

#[test]
fn assertion_identity_is_canonical_across_input_order_and_payload_key_order() {
    let original = fact();
    let mut definition = original.definition().clone();
    definition.fixed_inputs.reverse();
    definition.native_versions.reverse();
    definition.support_groups.reverse();
    definition.payload = serde_json::from_str(r#"{"second":2,"first":1}"#).unwrap();
    let reordered = AssertionSemanticVersion::new(definition).unwrap();
    assert_eq!(original.identity(), reordered.identity());
    assert_eq!(original.content_sha256(), reordered.content_sha256());
    original.validate().unwrap();
    round_trip(&original);
}

#[test]
fn semantic_changes_append_different_assertion_versions() {
    let original = fact();
    let mut definitions = vec![original.definition().clone(); 8];
    definitions[0].confidence = Confidence::Corroborated;
    definitions[1].assessment_rule = "independent-metadata-v2".into();
    definitions[2].parser_version = "parser-2".into();
    definitions[3].policy_version = "policy-2".into();
    definitions[4].payload = json!({"first": 1, "second": 3});
    definitions[5].scope = EvidenceScope::relation("different-relation").unwrap();
    definitions[6].native_versions = vec![NativeVersion::LvmLabel];
    definitions[7].predicate = "different-predicate".into();
    for definition in definitions {
        let updated = AssertionSemanticVersion::new(definition).unwrap();
        assert_ne!(
            original.identity().version_id(),
            updated.identity().version_id()
        );
        assert_eq!(
            original.identity().logical_key(),
            updated.identity().logical_key()
        );
    }
}

#[test]
fn assertion_version_rejects_forged_digest_payload_and_unknown_fields() {
    let original = fact();
    for path in [
        "",
        "/definition",
        "/identity",
        "/definition/nativeVersions/0",
    ] {
        rejects_unknown(&original, path);
    }
    for pointer in [
        "/contentSha256",
        "/identity/versionId",
        "/definition/payload/first",
    ] {
        let mut value = serde_json::to_value(&original).unwrap();
        *value.pointer_mut(pointer).unwrap() = json!("changed");
        assert!(serde_json::from_value::<AssertionSemanticVersion>(value).is_err());
    }
    let mut definition = original.definition().clone();
    definition.payload = json!({"number": 1.5});
    assert!(AssertionSemanticVersion::new(definition).is_err());
}

#[test]
fn assertions_reject_missing_duplicate_and_foreign_case_support() {
    let original = fact();
    let mut definition = original.definition().clone();
    definition.fixed_inputs.pop();
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::MissingFixedInput)
    ));
    let mut definition = original.definition().clone();
    definition
        .fixed_inputs
        .push(definition.fixed_inputs[0].clone());
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::Duplicate { .. })
    ));
    let mut definition = original.definition().clone();
    definition.case_id = "case-b".into();
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::CrossCaseReference)
    ));
}

#[test]
fn receipt_references_cannot_become_attempt_specific_fact_inputs() {
    let original = fact();
    let mut definition = original.definition().clone();
    definition
        .fixed_inputs
        .push(EvidenceRef::receipt(claim().receipt().clone()).unwrap());
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::ExecutionSpecificFact)
    ));
}

#[test]
fn all_required_and_selected_replica_groups_have_different_dependencies() {
    let copies = members();
    let selected = copies[0].evidence().clone();
    let all = SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::AllRequired,
        copies.clone(),
    )
    .unwrap();
    let replicas = SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::SelectedReplica {
            selected: selected.clone(),
            selection_witness_blake3: blake3::hash(b"replica-comparison").to_string(),
        },
        copies,
    )
    .unwrap();
    assert_eq!(all.required_inputs().len(), 2);
    assert_eq!(replicas.required_inputs(), vec![&selected]);
    assert_eq!(replicas.members().len(), 2);
    assert_ne!(
        all.canonical_id().unwrap(),
        replicas.canonical_id().unwrap()
    );
    round_trip(&all);
    round_trip(&replicas);
    assert!(SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::SelectedReplica {
            selected: source("unlisted-copy", 1),
            selection_witness_blake3: blake3::hash(b"replica-comparison").to_string(),
        },
        members(),
    )
    .is_err());
}

#[test]
fn native_recovery_keeps_joint_helpers_slots_algorithm_and_version_conditions() {
    let group = recovery_group();
    assert_eq!(group.required_inputs().len(), 2);
    assert!(group.members().iter().all(|member| member.slot().is_some()));
    round_trip(&group);
    rejects_unknown(&group, "/semantics/algorithm");
    let mut invalid = serde_json::to_value(&group).unwrap();
    invalid["members"][1]["slot"] = invalid["members"][0]["slot"].clone();
    assert!(serde_json::from_value::<SupportGroup>(invalid).is_err());
    let mut without_object_versions = serde_json::to_value(&group).unwrap();
    without_object_versions["semantics"]["versionConditions"] = json!([]);
    let native_only: SupportGroup = serde_json::from_value(without_object_versions).unwrap();
    assert_eq!(native_only.members(), group.members());
    assert!(matches!(
        native_only.semantics(),
        SupportSemantics::NativeRecovery { version_conditions, .. } if version_conditions.is_empty()
    ));
    round_trip(&native_only);
    let mut invalid = serde_json::to_value(&native_only).unwrap();
    invalid["members"] = json!([]);
    assert!(serde_json::from_value::<SupportGroup>(invalid).is_err());
    let mut invalid = serde_json::to_value(&group).unwrap();
    invalid["semantics"]["versionConditions"] =
        json!(["object-version-existing", "object-version-existing"]);
    assert!(serde_json::from_value::<SupportGroup>(invalid).is_err());
}

#[test]
fn independent_observations_preserve_empty_inputs_and_supports_with_bounded_sets() {
    let mut definition = fact().definition().clone();
    definition.fixed_inputs.clear();
    definition.support_groups.clear();
    definition.confidence = Confidence::Candidate;
    definition.assessment_rule = "native-source-observation-v1".into();
    let observation = AssertionSemanticVersion::new(definition.clone()).unwrap();
    observation.validate().unwrap();
    round_trip(&observation);
    definition.fixed_inputs = vec![source("source-a", 1); 1_025];
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::CollectionBound {
            field: "fixed_inputs"
        })
    ));
    let mut definition = observation.definition().clone();
    definition.fixed_inputs = vec![source("source-a", 1), source("source-a", 1)];
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::Duplicate {
            field: "fixed_inputs"
        })
    ));
    let mut definition = fact().definition().clone();
    definition.support_groups = vec![definition.support_groups[0].clone(); 257];
    assert!(matches!(
        AssertionSemanticVersion::new(definition),
        Err(EvidenceLineageError::CollectionBound {
            field: "support_groups"
        })
    ));
}

#[test]
fn recovery_version_conditions_must_be_fixed_input_object_versions() {
    let mut definition = fact().definition().clone();
    definition.support_groups = vec![recovery_group()];
    assert!(matches!(
        AssertionSemanticVersion::new(definition.clone()),
        Err(EvidenceLineageError::MissingFixedInput)
    ));
    definition.fixed_inputs.push(
        EvidenceRef::object_version("case-a", ObjectVersionId("object-version-existing".into()))
            .unwrap(),
    );
    round_trip(&AssertionSemanticVersion::new(definition).unwrap());
}

#[test]
fn required_groups_and_nested_unit_variants_reject_unknown_fields() {
    let group = SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::AllRequired,
        members(),
    )
    .unwrap();
    for path in ["", "/scope", "/semantics", "/members/0", "/members/0/scope"] {
        rejects_unknown(&group, path);
    }
    let available = EvidenceAvailability::available();
    rejects_unknown(&available, "");
    round_trip(&available);
}

#[test]
fn independent_execution_links_reuse_one_fact_across_runs_and_attempts() {
    let assertion = fact();
    let subject = EvidenceRef::assertion(assertion.identity().clone()).unwrap();
    let first = link(subject.clone(), "run-a", "attempt-a", claim());
    let second = link(subject.clone(), "run-b", "attempt-b", claim());
    assert_eq!(first.subject(), second.subject());
    assert_ne!(first.id(), second.id());
    assert_eq!(assertion.identity(), fact().identity());
    assert_eq!(first, link(subject, "run-a", "attempt-a", claim()));
    first.validate().unwrap();
    round_trip(&first);
    rejects_unknown(&first, "/attempt");
    let mut invalid = serde_json::to_value(first).unwrap();
    invalid["attempt"]["owner"] = json!("changed-owner");
    assert!(serde_json::from_value::<ExecutionEvidenceLink>(invalid).is_err());
}

#[test]
fn native_observations_and_object_versions_keep_their_identity_across_attempts() {
    let first = native_observation_index("attempt-a", "receipt-a");
    let second = native_observation_index("attempt-b", "receipt-b");
    assert_ne!(first.attempt_id, second.attempt_id);
    assert_ne!(first.receipt, second.receipt);
    assert_eq!(first.id, second.id);
    let native_object = storage_object_version();
    let original = native_fact(&first, &native_object);
    let repeated = native_fact(&second, &native_object);
    assert_eq!(original.identity(), repeated.identity());
    assert_eq!(original.content_sha256(), repeated.content_sha256());
    assert_eq!(
        original.definition().subject.object_version_id(),
        Some(&native_object.id)
    );
    assert_eq!(
        original.definition().fixed_inputs[0].observation_id(),
        Some(&first.id)
    );
    let first_receipt = snapshot_receipt("attempt-a");
    let second_receipt = snapshot_receipt("attempt-b");
    assert_ne!(first_receipt.id, second_receipt.id);
    let subject = EvidenceRef::assertion(original.identity().clone()).unwrap();
    let first_link = link(
        subject.clone(),
        "run-a",
        "attempt-a",
        snapshot_claim(&first_receipt),
    );
    let second_link = link(
        subject,
        "run-b",
        "attempt-b",
        snapshot_claim(&second_receipt),
    );
    assert_ne!(first_link.id(), second_link.id());
    assert_eq!(first_link.subject(), second_link.subject());
    assert_eq!(
        first_link.verification().receipt().generation(),
        second_link.verification().receipt().generation()
    );
    round_trip(&original);
}

#[test]
fn storage_object_identity_rejects_mapping_and_native_version_substitution() {
    let original = storage_object_version();
    original.validate().unwrap();
    let mut mapping = original.clone();
    mapping.mapping_digest = "e".repeat(64);
    assert!(mapping.validate().is_err());
    let mut native = original.clone();
    native.native_versions = vec![NativeVersion::Md {
        metadata_version: domain::structure::MdMetadataVersion::V1_2,
        events: 99,
    }];
    assert!(native.validate().is_err());
    let mut parser = original;
    parser.adapter_version = "changed-adapter-version".into();
    assert!(parser.validate().is_err());
}

#[test]
fn payload_digest_and_verification_leave_candidate_confidence_unchanged() {
    let mut definition = fact().definition().clone();
    definition.confidence = Confidence::Candidate;
    let candidate = AssertionSemanticVersion::new(definition).unwrap();
    assert_eq!(candidate.content_sha256().len(), 64);
    let subject = EvidenceRef::assertion(candidate.identity().clone()).unwrap();
    let execution = link(subject, "run-a", "attempt-a", claim());
    assert_eq!(
        execution.verification().kind(),
        VerificationKind::ContentDigest
    );
    assert_eq!(candidate.definition().confidence, Confidence::Candidate);
    round_trip(&candidate);
}

#[test]
fn target_execution_rejects_cross_case_and_wrong_generation_receipts() {
    let target = EvidenceRef::target(generation("catalog-other"), "target-a").unwrap();
    assert!(matches!(
        ExecutionEvidenceLink::new(target, "run-a", "work-a", attempt("a"), claim()),
        Err(EvidenceLineageError::ReceiptGenerationMismatch)
    ));
    let subject = EvidenceRef::source_revision(revision("source-a", 1)).unwrap();
    assert!(matches!(
        ExecutionEvidenceLink::new(subject, "run-a", "work-a", attempt("a"), claim()),
        Err(EvidenceLineageError::InvalidExecutionSubject)
    ));
    let target = EvidenceRef::target(
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case-b".into(),
                ..revision("source-a", 1)
            },
            "catalog-a",
        )
        .unwrap(),
        "target-a",
    )
    .unwrap();
    assert!(matches!(
        ExecutionEvidenceLink::new(target, "run-a", "work-a", attempt("a"), claim()),
        Err(EvidenceLineageError::CrossCaseReference)
    ));
}

#[test]
fn confidence_coverage_and_current_availability_are_independent_values() {
    let original = fact();
    assert_eq!(original.definition().confidence, Confidence::Proven);
    let gap =
        AvailabilityGap::new(source("source-a", 1), UnavailableReason::SourceDeleted).unwrap();
    let availability = EvidenceAvailability::unavailable(vec![gap]).unwrap();
    assert!(!availability.is_available());
    assert_eq!(
        availability.gaps()[0].reason(),
        UnavailableReason::SourceDeleted
    );
    assert_eq!(original.identity(), fact().identity());
    round_trip(&availability);
    assert!(EvidenceAvailability::unavailable(Vec::new()).is_err());
    for reason in [
        UnavailableReason::ReceiptMissing,
        UnavailableReason::VersionConflict,
        UnavailableReason::Unlinked,
    ] {
        round_trip(&AvailabilityGap::new(source("source-a", 1), reason).unwrap());
    }
}

#[test]
fn byte_verification_rejects_namespace_relation_and_coverage_overclaims() {
    let receipt = claim().receipt().clone();
    assert!(VerificationClaim::new(
        receipt.clone(),
        VerificationKind::SemanticRelation,
        EvidenceScope::relation("managed-by").unwrap(),
        None,
    )
    .is_err());
    assert!(VerificationClaim::new(
        receipt.clone(),
        VerificationKind::ContentDigest,
        EvidenceScope::namespace("root", digest("selector")).unwrap(),
        None,
    )
    .is_err());
    assert!(VerificationClaim::new(
        receipt,
        VerificationKind::RangeCoverage,
        EvidenceScope::bytes(ByteRangeSet::full(32).unwrap()).unwrap(),
        None,
    )
    .is_err());
}

#[test]
fn partial_byte_coverage_preserves_unknown_intervals_without_upgrading_confidence() {
    let range = ByteRange::new(0, 32).unwrap();
    let coverage = TargetCoverage::Bytes(ByteCoverage {
        target_size: 32,
        requested: vec![range],
        verified: vec![ByteRange::new(0, 16).unwrap()],
        native_holes: Vec::new(),
        unknown: vec![ByteRange::new(16, 16).unwrap()],
        unreadable: Vec::new(),
    });
    let claim = VerificationClaim::new(
        claim().receipt().clone(),
        VerificationKind::RangeCoverage,
        EvidenceScope::bytes(ByteRangeSet::full(32).unwrap()).unwrap(),
        Some(coverage),
    )
    .unwrap();
    assert!(!claim.coverage().unwrap().is_complete().unwrap());
    round_trip(&claim);
    rejects_unknown(&claim, "/coverage");
    rejects_unknown(&claim, "/coverage/coverage");
    let mut wrong_scope = serde_json::to_value(&claim).unwrap();
    wrong_scope["scope"]["ranges"] =
        json!({"targetSize": 64, "ranges": [{"start": 0, "length": 64}]});
    assert!(serde_json::from_value::<VerificationClaim>(wrong_scope).is_err());
}

#[test]
fn namespace_verification_binds_native_namespace_and_exact_query_selector() {
    let coverage = TargetCoverage::Namespace(NamespaceCoverage {
        manifest: None,
        context: CoverageContext {
            view_id: "existing-namespace-view".into(),
            native_namespace: "cephfs-a".into(),
            version: VersionBoundary::new(
                "existing-cephfs".into(),
                "fsmap-epoch".into(),
                "7".into(),
                digest("fsmap"),
            )
            .unwrap(),
        },
        root_id: "root-a".into(),
        query_blake3: blake3::hash(b"namespace-query").to_string(),
        ordering_id: "native-directory-order".into(),
        pages: vec![NamespacePage {
            input_cursor: None,
            first_ordinal: 0,
            object_count: 0,
            page_sha256: digest("empty-page"),
            verified: true,
            end: NamespacePageEnd::Eof {
                witness_sha256: digest("eof"),
            },
        }],
    });
    let scope = EvidenceScope::for_coverage(&coverage).unwrap();
    let receipt = ReceiptRef::new(
        ReceiptKind::SourcePublication,
        generation("catalog-a"),
        "existing-namespace-receipt",
    )
    .unwrap();
    let claim = VerificationClaim::new(
        receipt.clone(),
        VerificationKind::NamespaceCoverage,
        scope,
        Some(coverage.clone()),
    )
    .unwrap();
    assert!(claim.coverage().unwrap().is_complete().unwrap());
    round_trip(&claim);
    assert!(VerificationClaim::new(
        receipt,
        VerificationKind::NamespaceCoverage,
        EvidenceScope::namespace("cephfs-a", digest("other-query")).unwrap(),
        Some(coverage),
    )
    .is_err());
    rejects_unknown(&claim, "/coverage/coverage/context/version");
}

#[test]
fn zero_length_content_coverage_has_an_explicit_empty_range_scope() {
    let coverage = TargetCoverage::Bytes(ByteCoverage {
        target_size: 0,
        requested: Vec::new(),
        verified: Vec::new(),
        native_holes: Vec::new(),
        unknown: Vec::new(),
        unreadable: Vec::new(),
    });
    let scope = EvidenceScope::for_coverage(&coverage).unwrap();
    assert_eq!(scope.ranges().unwrap().target_size(), 0);
    let claim = VerificationClaim::new(
        claim().receipt().clone(),
        VerificationKind::RangeCoverage,
        scope,
        Some(coverage),
    )
    .unwrap();
    round_trip(&claim);
}

#[test]
fn existing_snapshot_and_read_receipt_identifiers_are_preserved() {
    let snapshot = SnapshotAnalysisReceipt::new(
        revision("source-a", 1),
        vec![revision("source-a", 1)],
        "target-a".into(),
        BTreeSet::from(["capability-a".into()]),
        "catalog-a".into(),
        digest("scope"),
        digest("output"),
        attempt("a"),
        "analyzer-a".into(),
        "policy-1".into(),
    )
    .unwrap();
    let reference = ReceiptRef::from_snapshot(&snapshot).unwrap();
    assert_eq!(reference.id(), snapshot.id);
    assert_eq!(reference.kind(), ReceiptKind::SnapshotAnalysis);
    assert_eq!(
        reference.generation().generation(),
        snapshot.generation_identity
    );
    round_trip(&reference);
    rejects_unknown(&reference, "/generation/sourceRevision");
    let read = VerificationReceipt {
        id: "existing-read-receipt-id".into(),
        source_revision: revision("source-a", 1),
        dependency_revisions: vec![revision("source-a", 1)],
        scope_fingerprint: digest("scope"),
        generation_identity: "catalog-a".into(),
        target_fingerprint: digest("target"),
        adapter_version: "adapter-1".into(),
        policy_version: "policy-1".into(),
        ranges: ByteRangeSet::full(32).unwrap(),
        bytes_verified: 32,
        output_sha256: digest("output"),
        expected_sha256: None,
        verification: ReadVerification::ContentDigest,
        attempt: attempt("a"),
        native_trace: None,
    };
    assert_eq!(ReceiptRef::from_verification(&read).unwrap().id(), read.id);
}

#[test]
fn typed_enumerations_reject_unknown_variants() {
    let mut value = serde_json::to_value(fact()).unwrap();
    value["definition"]["confidence"] = json!("inferred");
    assert!(serde_json::from_value::<AssertionSemanticVersion>(value).is_err());
    let mut value = serde_json::to_value(fact()).unwrap();
    value["definition"]["nativeVersions"][0]["kind"] = json!("unknown_format");
    assert!(serde_json::from_value::<AssertionSemanticVersion>(value).is_err());
    let mut value = serde_json::to_value(recovery_group()).unwrap();
    value["semantics"]["kind"] = json!("any_helper_is_sufficient");
    assert!(serde_json::from_value::<SupportGroup>(value).is_err());
    let mut value = serde_json::to_value(claim()).unwrap();
    value["kind"] = json!("unbounded_proof");
    assert!(serde_json::from_value::<VerificationClaim>(value).is_err());
    let mut value = serde_json::to_value(claim().receipt()).unwrap();
    value["kind"] = json!("unknown_receipt");
    assert!(serde_json::from_value::<ReceiptRef>(value).is_err());
}

#[test]
fn bounded_query_round_trips_and_cursor_binds_the_exact_snapshot() {
    let original = query(LineageDirection::Reverse, 7);
    let cursor = cursor(&original);
    let continued = original.clone().with_cursor(cursor.clone()).unwrap();
    round_trip(&continued);
    assert_eq!(
        continued.fingerprint().unwrap(),
        original.fingerprint().unwrap()
    );
    assert_eq!(cursor.visited(), &[original.subject().clone()]);
    assert_eq!(cursor.frontier()[0].depth(), 1);
    assert!(matches!(
        query(LineageDirection::Reverse, 8).with_cursor(cursor),
        Err(EvidenceLineageError::CursorBindingMismatch)
    ));
}

#[test]
fn cursor_cannot_cross_subject_direction_budget_filters_or_case() {
    let original = query(LineageDirection::Reverse, 7);
    let cursor = cursor(&original);
    let mut variants = vec![serde_json::to_value(&original).unwrap(); 5];
    variants[0]["subject"] = serde_json::to_value(source("source-b", 1)).unwrap();
    variants[1]["options"]["direction"] = json!("forward");
    variants[2]["options"]["budget"]["maxDepth"] = json!(5);
    variants[3]["options"]["relations"] = json!(["observation"]);
    variants[4]["subject"]["sourceRevision"]["caseId"] = json!("case-b");
    variants[4]["snapshot"]["caseId"] = json!("case-b");
    for value in variants {
        let changed = serde_json::from_value::<LineageQuery>(value).unwrap();
        assert!(matches!(
            changed.with_cursor(cursor.clone()),
            Err(EvidenceLineageError::CursorBindingMismatch)
        ));
    }
}

#[test]
fn cursor_rejects_repeated_nodes_cycles_changed_state_and_exhausted_page_budget() {
    let query = query(LineageDirection::Forward, 7);
    assert!(LineageCursor::new(
        &query,
        vec![query.subject().clone(), query.subject().clone()],
        vec![LineageFrontier::new(source("source-b", 1), 1).unwrap()],
        2,
        1,
    )
    .is_err());
    assert!(LineageCursor::new(
        &query,
        vec![query.subject().clone()],
        vec![LineageFrontier::new(query.subject().clone(), 1).unwrap()],
        1,
        1,
    )
    .is_err());
    let original = cursor(&query);
    let mut value = serde_json::to_value(&original).unwrap();
    value["edgesVisited"] = json!(2);
    assert!(serde_json::from_value::<LineageCursor>(value).is_err());
    assert!(LineageCursor::new(
        &query,
        vec![query.subject().clone()],
        original.frontier().to_vec(),
        1,
        query.options().budget().max_pages(),
    )
    .is_err());
}

#[test]
fn query_budget_and_nested_query_fields_fail_validation() {
    for values in [
        (0, 8, 8, 8, 4),
        (65, 8, 8, 8, 4),
        (4, 0, 8, 8, 4),
        (4, 8, 0, 8, 4),
        (4, 8, 8, 0, 4),
        (4, 8, 8, 8, 0),
        (4, 8, 8, 8, 9),
    ] {
        assert!(LineageBudget::new(values.0, values.1, values.2, values.3, values.4).is_err());
    }
    let query = query(LineageDirection::Reverse, 7);
    for path in [
        "",
        "/options",
        "/options/budget",
        "/snapshot",
        "/subject/sourceRevision",
    ] {
        rejects_unknown(&query, path);
    }
    let continued = query.clone().with_cursor(cursor(&query)).unwrap();
    for path in ["/cursor", "/cursor/frontier/0", "/cursor/snapshot"] {
        rejects_unknown(&continued, path);
    }
}

fn revision(source_id: &str, revision: u64) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "case-a".into(),
        source_id: source_id.into(),
        revision,
    }
}

fn generation(name: &str) -> GenerationRef {
    GenerationRef::new(revision("source-a", 1), name).unwrap()
}

fn source(source_id: &str, revision_id: u64) -> EvidenceRef {
    EvidenceRef::source_revision(revision(source_id, revision_id)).unwrap()
}

fn file(source_id: &str, revision_id: u64, generation: &str) -> EvidenceRef {
    EvidenceRef::file(
        GenerationRef::new(revision(source_id, revision_id), generation).unwrap(),
        FileEntryId("local-a".into()),
    )
    .unwrap()
}

fn members() -> Vec<SupportMember> {
    ["source-a", "source-b"]
        .into_iter()
        .enumerate()
        .map(|(slot, id)| {
            SupportMember::new(
                source(id, 1),
                "data",
                EvidenceScope::subject(),
                Some(slot as u32),
            )
            .unwrap()
        })
        .collect()
}

fn fact() -> AssertionSemanticVersion {
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: "case-a".into(),
        logical_key: "logical-relation-a".into(),
        subject: EvidenceRef::object_version(
            "case-a",
            ObjectVersionId("existing-object-v1".into()),
        )
        .unwrap(),
        predicate: "content-derived-from".into(),
        scope: EvidenceScope::relation("content-derived-from").unwrap(),
        native_versions: vec![
            NativeVersion::LvmLabel,
            NativeVersion::LvmCommitted {
                vg_uuid: "vg-a".into(),
                seqno: 7,
            },
        ],
        fixed_inputs: vec![source("source-a", 1), source("source-b", 1)],
        support_groups: vec![SupportGroup::new(
            EvidenceScope::subject(),
            SupportSemantics::AllRequired,
            members(),
        )
        .unwrap()],
        confidence: Confidence::Proven,
        assessment_rule: "native-identity-and-mapping-v1".into(),
        parser_id: "existing-lvm-parser".into(),
        parser_version: "parser-1".into(),
        policy_version: "policy-1".into(),
        payload: json!({"first": 1, "second": 2}),
    })
    .unwrap()
}

fn recovery_group() -> SupportGroup {
    SupportGroup::new(
        EvidenceScope::bytes(ByteRangeSet::full(32).unwrap()).unwrap(),
        SupportSemantics::NativeRecovery {
            algorithm: NativeAlgorithmRef {
                id: "native-md-xor".into(),
                version: "1".into(),
                parameters_blake3: blake3::hash(b"parameters").to_string(),
                version_witness_blake3: blake3::hash(b"versions").to_string(),
            },
            version_conditions: vec![ObjectVersionId("object-version-existing".into())],
        },
        members()
            .into_iter()
            .map(|member| {
                SupportMember::new(
                    member.evidence().clone(),
                    member.role(),
                    EvidenceScope::bytes(ByteRangeSet::full(32).unwrap()).unwrap(),
                    member.slot(),
                )
                .unwrap()
            })
            .collect(),
    )
    .unwrap()
}

fn native_observation_index(attempt_id: &str, receipt: &str) -> ObservationIndex {
    ObservationIndex::new(
        revision("source-a", 1),
        &NativeObservation {
            native_identity: "native-vg-metadata".into(),
            version: NativeVersion::LvmCommitted {
                vg_uuid: "native-vg".into(),
                seqno: 7,
            },
            location: ObservationLocation::SourceWindow {
                byte_offset: 4096,
                byte_length: 512,
            },
            parser_version: "existing-parser-1".into(),
            native_checksum_verified: true,
            details: json!({"logicalVolume": "native-lv"}),
        },
        digest("native-vg-details"),
        attempt_id.into(),
        "catalog-a".into(),
        digest(receipt),
    )
    .unwrap()
}

fn storage_object_version() -> StorageObjectVersion {
    StorageObjectVersion::new(
        NativeObjectId::new("existing-lvm", "logical-volume", "native-lv", "native-vg").unwrap(),
        vec![AcquisitionId::new("existing-acquisition").unwrap()],
        "source-a".into(),
        "derived-lv".into(),
        "existing-lvm-1".into(),
        "policy-1".into(),
        digest("native-lv-mapping"),
        vec![revision("source-a", 1)],
        vec![NativeVersion::LvmCommitted {
            vg_uuid: "native-vg".into(),
            seqno: 7,
        }],
        RevisionConsistency::Coherent,
        StorageObjectVersionKind::DerivedOutput,
    )
    .unwrap()
}

fn native_fact(
    observation: &ObservationIndex,
    object: &StorageObjectVersion,
) -> AssertionSemanticVersion {
    let evidence =
        EvidenceRef::observation(observation.source.clone(), observation.id.clone()).unwrap();
    let member = SupportMember::new(
        evidence.clone(),
        "committed-metadata",
        EvidenceScope::subject(),
        None,
    )
    .unwrap();
    let mut definition = fact().definition().clone();
    definition.subject = EvidenceRef::object_version("case-a", object.id.clone()).unwrap();
    definition.native_versions = object.native_versions.clone();
    definition.fixed_inputs = vec![evidence];
    definition.support_groups = vec![SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::AllRequired,
        vec![member],
    )
    .unwrap()];
    AssertionSemanticVersion::new(definition).unwrap()
}

fn snapshot_receipt(attempt_id: &str) -> SnapshotAnalysisReceipt {
    SnapshotAnalysisReceipt::new(
        revision("source-a", 1),
        vec![revision("source-a", 1)],
        "target-a".into(),
        BTreeSet::from(["existing-capability".into()]),
        "catalog-a".into(),
        digest("scope"),
        digest("output"),
        attempt(attempt_id),
        "existing-analyzer".into(),
        "policy-1".into(),
    )
    .unwrap()
}

fn snapshot_claim(receipt: &SnapshotAnalysisReceipt) -> VerificationClaim {
    VerificationClaim::new(
        ReceiptRef::from_snapshot(receipt).unwrap(),
        VerificationKind::MetadataAnalysis,
        EvidenceScope::subject(),
        None,
    )
    .unwrap()
}

fn claim() -> VerificationClaim {
    VerificationClaim::new(
        ReceiptRef::new(
            ReceiptKind::ReadVerification,
            generation("catalog-a"),
            "existing-receipt-a",
        )
        .unwrap(),
        VerificationKind::ContentDigest,
        EvidenceScope::bytes(ByteRangeSet::full(32).unwrap()).unwrap(),
        None,
    )
    .unwrap()
}

fn attempt(id: &str) -> StructureAttemptRef {
    StructureAttemptRef {
        attempt_id: id.into(),
        owner: "owner-a".into(),
    }
}

fn link(
    subject: EvidenceRef,
    run_id: &str,
    attempt_id: &str,
    verification: VerificationClaim,
) -> ExecutionEvidenceLink {
    ExecutionEvidenceLink::new(
        subject,
        run_id,
        "existing-work-key",
        attempt(attempt_id),
        verification,
    )
    .unwrap()
}

fn query(direction: LineageDirection, high_water: u64) -> LineageQuery {
    LineageQuery::new(
        source("source-a", 1),
        LineageQueryOptions::new(
            direction,
            vec![
                LineageRelationKind::ContentDependency,
                LineageRelationKind::NativeRecovery,
            ],
            LineageBudget::new(4, 8, 16, 4, 4).unwrap(),
            true,
            true,
        )
        .unwrap(),
        LineageSnapshot::new("case-a", digest("manifest"), high_water).unwrap(),
    )
    .unwrap()
}

fn cursor(query: &LineageQuery) -> LineageCursor {
    LineageCursor::new(
        query,
        vec![query.subject().clone()],
        vec![LineageFrontier::new(source("source-b", 1), 1).unwrap()],
        1,
        1,
    )
    .unwrap()
}

fn digest(value: &str) -> String {
    canonical_identity_digest("lineage-test-value-v1", value).unwrap()
}

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) {
    let encoded = serde_json::to_string(value).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&encoded).unwrap(), value);
}

fn rejects_unknown<T: Serialize + DeserializeOwned>(value: &T, path: &str) {
    let mut encoded = serde_json::to_value(value).unwrap();
    let object = encoded.pointer_mut(path).unwrap().as_object_mut().unwrap();
    object.insert("unknownField".into(), Value::Bool(true));
    assert!(serde_json::from_value::<T>(encoded).is_err(), "{path}");
}
