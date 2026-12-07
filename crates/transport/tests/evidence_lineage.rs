use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceAvailability,
        EvidenceRef, EvidenceScope, ExecutionEvidenceLink, GenerationRef, LineageEntry,
        LineageFact, LineagePage, LineageRelationKind, LineageSupport, LineageSupportGroup,
        ReceiptKind, ReceiptRef, SupportGroup, SupportMember, SupportSemantics, VerificationClaim,
        VerificationKind,
    },
    structure::{ByteRange, ByteRangeSet, NativeVersion, SourceRevisionRef, StructureAttemptRef},
};
use prost::Message;
use transport::{evidence_reference, lineage, proto::meow::lineage::v1 as wire};

fn generation() -> GenerationRef {
    GenerationRef::new(
        SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: u64::MAX,
        },
        "catalog",
    )
    .unwrap()
}

fn page(entries: Vec<LineageEntry>) -> LineagePage {
    LineagePage {
        subject: EvidenceRef::target(generation(), "target").unwrap(),
        manifest_sha256: "a".repeat(64),
        high_water: 9_007_199_254_740_993,
        entries,
        nodes_visited: 2,
        edges_visited: 1,
        stop_reasons: Vec::new(),
        next_cursor: None,
    }
}

fn decode(value: LineagePage) -> wire::LineagePage {
    let sizing = lineage::sizing();
    let entries_bytes = value
        .entries
        .iter()
        .map(|entry| (sizing.entry_bytes)(entry).unwrap())
        .sum();
    let length = (sizing.response_bytes)(&value, entries_bytes).unwrap();
    let encoded = lineage::response(Ok(value));
    assert_eq!(length, encoded.len());
    let result = wire::ReadLineageResponse::decode(encoded.as_slice())
        .unwrap()
        .result
        .unwrap();
    match result {
        wire::read_lineage_response::Result::Value(value) => value,
        wire::read_lineage_response::Result::Error(error) => panic!("{error:?}"),
    }
}

fn byte_scope() -> EvidenceScope {
    EvidenceScope::bytes(
        ByteRangeSet::new(
            u64::MAX,
            [ByteRange::new(9_007_199_254_740_993, 4096).unwrap()],
        )
        .unwrap(),
    )
    .unwrap()
}

fn fact() -> AssertionSemanticVersion {
    let source = EvidenceRef::source_revision(generation().source_revision().clone()).unwrap();
    let scope = byte_scope();
    let group = SupportGroup::new(
        scope.clone(),
        SupportSemantics::AllRequired,
        vec![SupportMember::new(source.clone(), "parent", scope.clone(), Some(0)).unwrap()],
    )
    .unwrap();
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: "case".into(),
        logical_key: "native-proof".into(),
        subject: EvidenceRef::target(generation(), "target").unwrap(),
        predicate: "native-proof".into(),
        scope,
        native_versions: vec![NativeVersion::Btrfs {
            fsid: "filesystem".into(),
            generation: u64::MAX,
            device_count: 9_007_199_254_740_993,
            mapping_sha256: "b".repeat(64),
        }],
        fixed_inputs: vec![source],
        support_groups: vec![group],
        confidence: Confidence::Corroborated,
        assessment_rule: "native-rule".into(),
        parser_id: "native-parser".into(),
        parser_version: "1".into(),
        policy_version: "1".into(),
        payload: serde_json::json!({"privateCredential": "private-value-must-not-be-returned"}),
    })
    .unwrap()
}

#[test]
fn public_facts_preserve_structured_versions_inputs_and_ranges_without_the_payload() {
    let fact = fact();
    let model = LineageEntry::Fact {
        identity: fact.identity().clone(),
        content_sha256: fact.content_sha256().into(),
        definition: LineageFact::from(fact.definition()),
        relation: LineageRelationKind::NativeRecovery,
        ledger_sequence: u64::MAX,
    };
    let encoded = lineage::response(Ok(page(vec![model.clone()])));
    assert!(!String::from_utf8_lossy(&encoded).contains("private-value-must-not-be-returned"));
    let decoded = decode(page(vec![model]));
    let wire::entry::Entry::Fact(entry) = decoded.entries[0].entry.as_ref().unwrap() else {
        panic!("expected fact");
    };
    assert_eq!(entry.ledger_sequence, u64::MAX);
    assert_eq!(
        entry.identity.as_ref().unwrap().version_id,
        fact.identity().version_id()
    );
    let summary = entry.summary.as_ref().unwrap();
    let version = summary.native_versions[0].version.as_ref().unwrap();
    let transport::proto::meow::structure::operations::v1::native_version::Version::Btrfs(version) =
        version
    else {
        panic!("expected Btrfs native version");
    };
    assert_eq!(version.generation, u64::MAX);
    assert_eq!(version.device_count, 9_007_199_254_740_993);
    let scope = summary.scope.as_ref().unwrap();
    assert_eq!(scope.target_size, Some(u64::MAX));
    assert_eq!(scope.ranges[0].start, 9_007_199_254_740_993);
    assert_eq!(scope.ranges[0].length, 4096);
    assert_eq!(
        evidence_reference::from_proto(&summary.fixed_inputs[0]).unwrap(),
        fact.definition().fixed_inputs[0],
    );
    assert_eq!(
        evidence_reference::from_proto(
            summary.support_groups[0].members[0]
                .evidence
                .as_ref()
                .unwrap()
        )
        .unwrap(),
        fact.definition().fixed_inputs[0],
    );
}

#[test]
fn selected_replica_and_execution_links_keep_their_exact_references_and_receipts() {
    let fact = fact();
    let source = fact.definition().fixed_inputs[0].clone();
    let group = &fact.definition().support_groups[0];
    let support = LineageSupport {
        link_id: "support".into(),
        assertion: fact.identity().clone(),
        relation: LineageRelationKind::SelectedReplica,
        subject: fact.definition().subject.clone(),
        input: source.clone(),
        required: true,
        group: Some(LineageSupportGroup {
            group_id: group.canonical_id().unwrap(),
            scope: group.scope().clone(),
            semantics: SupportSemantics::SelectedReplica {
                selected: source.clone(),
                selection_witness_sha256: "c".repeat(64),
            },
            member_count: 1,
        }),
        member: Some(group.members()[0].clone()),
    };
    let receipt = ReceiptRef::new(ReceiptKind::ReadVerification, generation(), "receipt").unwrap();
    let link = ExecutionEvidenceLink::new(
        EvidenceRef::assertion(fact.identity().clone()).unwrap(),
        "run",
        "work",
        StructureAttemptRef {
            attempt_id: "attempt".into(),
            owner: "owner".into(),
        },
        VerificationClaim::new(
            receipt.clone(),
            VerificationKind::ContentDigest,
            byte_scope(),
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let decoded = decode(page(vec![
        LineageEntry::Support { link: support },
        LineageEntry::Execution { link },
    ]));
    let wire::entry::Entry::Support(entry) = decoded.entries[0].entry.as_ref().unwrap() else {
        panic!("expected support");
    };
    let support = entry.summary.as_ref().unwrap();
    assert_eq!(
        support.assertion.as_ref().unwrap().version_id,
        fact.identity().version_id()
    );
    let semantics = support
        .group
        .as_ref()
        .unwrap()
        .semantics
        .as_ref()
        .unwrap()
        .semantics
        .as_ref()
        .unwrap();
    let wire::support_semantics::Semantics::SelectedReplica(replica) = semantics else {
        panic!("expected selected replica");
    };
    assert_eq!(
        evidence_reference::from_proto(replica.selected.as_ref().unwrap()).unwrap(),
        source,
    );
    let wire::entry::Entry::Execution(entry) = decoded.entries[1].entry.as_ref().unwrap() else {
        panic!("expected execution");
    };
    let execution = entry.summary.as_ref().unwrap();
    assert_eq!(execution.owner, "owner");
    assert_eq!(execution.attempt_id, "attempt");
    assert_eq!(
        transport::receipt_reference::from_proto(execution.receipt.clone().unwrap()).unwrap(),
        receipt,
    );
}

#[test]
fn relation_scopes_keep_their_predicate_and_empty_available_gaps() {
    let fact = fact();
    let mut public = LineageFact::from(fact.definition());
    public.scope = EvidenceScope::relation("deployment-control").unwrap();
    let decoded = decode(page(vec![
        LineageEntry::Node {
            reference: fact.definition().subject.clone(),
            depth: 0,
            availability: EvidenceAvailability::available(),
            linked: true,
        },
        LineageEntry::Fact {
            identity: fact.identity().clone(),
            content_sha256: fact.content_sha256().into(),
            definition: public,
            relation: LineageRelationKind::DeploymentControl,
            ledger_sequence: 1,
        },
    ]));
    let wire::entry::Entry::Node(node) = decoded.entries[0].entry.as_ref().unwrap() else {
        panic!("expected node");
    };
    let availability = node
        .summary
        .as_ref()
        .unwrap()
        .availability
        .as_ref()
        .unwrap();
    assert!(availability.available);
    assert!(availability.gaps.is_empty());
    let wire::entry::Entry::Fact(fact) = decoded.entries[1].entry.as_ref().unwrap() else {
        panic!("expected fact");
    };
    assert_eq!(
        fact.summary
            .as_ref()
            .unwrap()
            .scope
            .as_ref()
            .unwrap()
            .relation_predicate
            .as_deref(),
        Some("deployment-control"),
    );
}
