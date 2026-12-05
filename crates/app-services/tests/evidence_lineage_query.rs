#[path = "support/evidence_lineage_query_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;

use domain::evidence_lineage::{
    EvidenceAvailability, EvidenceRef, ExecutionEvidenceLink, LineageRelationKind,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    evidence_lineage_repo::{
        AssertionPublication, EvidenceLineageRepo, EvidenceSupportLink, HeadExpectation,
    },
};
use structure_runtime::evidence_lineage_service::{
    EvidenceLineageQueryError as Error, EvidenceLineageService,
};
use transport::dto::evidence_lineage::{
    EvidenceLineageDirectionDto as Direction, EvidenceLineageEntryDto as Entry,
    EvidenceLineagePageDto, EvidenceLineageRelationDto as Relation,
    EvidenceLineageStopReasonDto as Reason,
};

use fixture::{request, Fixture};

#[test]
fn actual_range_facts_support_and_execution_links_are_readonly_and_keep_native_versions() {
    let fixture = Fixture::new();
    let active = fixture.active();
    let service = EvidenceLineageService::new();
    let page = service
        .get(&active, &request(&fixture.fact_reference(0)))
        .unwrap();
    page.validate().unwrap();
    assert!(page.next_cursor.is_none());
    let mut facts = 0;
    let mut supports = 0;
    let mut executions = 0;
    for entry in &page.entries {
        match entry {
            Entry::Fact {
                identity_json,
                content_sha256,
                definition_json,
                summary,
                ..
            } => {
                assert_eq!(
                    *identity_json,
                    serde_json::to_string(fixture.facts[0].identity()).unwrap()
                );
                assert_eq!(content_sha256, fixture.facts[0].content_sha256());
                let value: serde_json::Value = serde_json::from_str(definition_json).unwrap();
                assert_eq!(value["confidence"], "candidate");
                assert_eq!(
                    serde_json::to_value(summary.confidence).unwrap(),
                    value["confidence"]
                );
                assert_eq!(
                    summary.subject.reference_json,
                    serde_json::to_string(&fixture.facts[0].definition().subject).unwrap()
                );
                assert!(value.get("payload").is_none());
                facts += 1;
            }
            Entry::Support { link_json, summary } => {
                let link: EvidenceSupportLink = serde_json::from_str(link_json).unwrap();
                assert_eq!(link.input, fixture.source());
                assert_eq!(&link.assertion, fixture.facts[0].identity());
                assert_eq!(summary.required, link.required);
                assert_eq!(summary.link_id, link.id);
                assert_eq!(
                    summary.input.reference_json,
                    serde_json::to_string(&link.input).unwrap()
                );
                supports += 1;
            }
            Entry::Execution { link_json, summary } => {
                let link: ExecutionEvidenceLink = serde_json::from_str(link_json).unwrap();
                assert_eq!(link, fixture.links[0]);
                assert_eq!(link.verification().receipt().id(), fixture.receipts[0].id());
                assert_eq!(summary.receipt_id, fixture.receipts[0].id());
                assert_eq!(summary.run_id, link.run_id());
                assert_eq!(summary.attempt_id, link.attempt().attempt_id);
                executions += 1;
            }
            Entry::Node {
                availability_json, ..
            } => {
                assert!(
                    serde_json::from_str::<EvidenceAvailability>(availability_json)
                        .unwrap()
                        .is_available()
                );
            }
        }
    }
    assert_eq!((facts, supports, executions), (1, 1, 1));
    assert_eq!(page.nodes_visited, "2");
    let encoded = serde_json::to_string(&page).unwrap();
    assert!(!encoded.contains(fixture.runtime.root.path().to_str().unwrap()));
    assert!(!encoded.contains("sourcePath"));
    let connection = active.connection().unwrap();
    assert_eq!(
        connection
            .pragma_query_value(None, "query_only", |row| row.get::<_, u32>(0))
            .unwrap(),
        1
    );
    assert!(connection
        .execute("UPDATE cases SET notes='forbidden'", [])
        .is_err());
}

#[test]
fn tiny_keyset_windows_continue_every_entry_without_duplicates_and_pin_the_high_water() {
    let fixture = Fixture::new();
    let published = fixture.published_ids();
    let active = fixture.active();
    let service = EvidenceLineageService::new();
    let mut query = request(&fixture.source());
    query.direction = Direction::Forward;
    query.page_size = 1;
    query.max_nodes = 1;
    query.max_edges = 1;
    let first = service.get(&active, &query).unwrap();
    let high_water = first.high_water.clone();
    let manifest = first.manifest_sha256.clone();
    let target = fixture.facts[0].definition().subject.clone();
    let later = fixture.metadata_fact(
        "later-control",
        target,
        fixture.source(),
        LineageRelationKind::DeploymentControl,
    );
    let mut entries = first.entries;
    query.cursor = first.next_cursor;
    for _ in 0..64 {
        if query.cursor.is_none() {
            break;
        }
        let page = service.get(&active, &query).unwrap();
        assert_eq!(page.high_water, high_water);
        assert_eq!(page.manifest_sha256, manifest);
        assert!(page.entries.len() <= 1);
        entries.extend(page.entries);
        query.cursor = page.next_cursor;
    }
    assert!(query.cursor.is_none());
    let mut node_ids = BTreeSet::new();
    let mut support_ids = BTreeSet::new();
    let mut fact_ids = BTreeSet::new();
    let mut execution_ids = BTreeSet::new();
    for entry in entries {
        match entry {
            Entry::Node { reference_json, .. } => {
                assert!(node_ids.insert(reference_json));
            }
            Entry::Support { link_json, .. } => {
                let link: EvidenceSupportLink = serde_json::from_str(&link_json).unwrap();
                assert!(support_ids.insert(link.id));
            }
            Entry::Fact { identity_json, .. } => {
                assert!(fact_ids.insert(identity_json));
            }
            Entry::Execution { link_json, .. } => {
                let link: ExecutionEvidenceLink = serde_json::from_str(&link_json).unwrap();
                assert!(execution_ids.insert(link.id().to_owned()));
            }
        }
    }
    assert_eq!(node_ids, published.nodes);
    assert_eq!(support_ids, published.supports);
    assert_eq!(fact_ids, published.facts);
    assert_eq!(execution_ids, published.executions);
    assert!(!fact_ids.contains(&serde_json::to_string(later.identity()).unwrap()));
}

#[test]
fn cursors_reject_mutation_other_sessions_subject_versions_directions_filters_and_budgets() {
    let fixture = Fixture::new();
    let active = fixture.active();
    let service = EvidenceLineageService::new();
    let mut original = request(&fixture.source());
    original.direction = Direction::Forward;
    original.page_size = 1;
    original.cursor = service.get(&active, &original).unwrap().next_cursor;
    assert!(original.cursor.is_some());
    let mut variants = vec![original.clone(); 9];
    variants[0].direction = Direction::Reverse;
    variants[1].include_execution = false;
    variants[2].relations = vec![Relation::Observation];
    variants[3].max_depth -= 1;
    variants[4].max_nodes -= 1;
    variants[5].max_edges -= 1;
    variants[6].page_bytes -= 1;
    variants[7].subject_json = serde_json::to_string(&fixture.fact_reference(0)).unwrap();
    let mut another_version = fixture.capture.source.clone();
    another_version.revision += 1;
    variants[8].subject_json =
        serde_json::to_string(&EvidenceRef::source_revision(another_version).unwrap()).unwrap();
    for changed in variants {
        assert!(matches!(
            service.get(&active, &changed),
            Err(Error::InvalidCursor)
        ));
    }
    assert!(matches!(
        service.get(&fixture.active(), &original),
        Err(Error::InvalidCursor)
    ));
    let mut altered = original.clone();
    let mut token = altered.cursor.take().unwrap().into_bytes();
    token[6] = if token[6] == b'a' { b'b' } else { b'a' };
    altered.cursor = Some(String::from_utf8(token).unwrap());
    assert!(matches!(
        service.get(&active, &altered),
        Err(Error::InvalidCursor)
    ));
    let mut foreign = fixture.capture.source.clone();
    foreign.case_id = "foreign-case".into();
    let foreign = request(&EvidenceRef::source_revision(foreign).unwrap());
    assert!(matches!(
        service.get(&active, &foreign),
        Err(Error::Unavailable)
    ));
}

#[test]
fn control_cycles_and_shared_parents_terminate_with_typed_reference_deduplication() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let target = fixture.facts[0].definition().subject.clone();
    fixture.metadata_fact(
        "reverse-control",
        source.clone(),
        target.clone(),
        LineageRelationKind::DeploymentControl,
    );
    let mut query = request(&source);
    query.direction = Direction::Forward;
    query.include_execution = false;
    let page = EvidenceLineageService::new()
        .get(&fixture.active(), &query)
        .unwrap();
    assert!(page.next_cursor.is_none());
    let nodes = page
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Node { reference_json, .. } => Some(reference_json),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(nodes.len(), 3);
    assert_eq!(page.nodes_visited, "3");
    let published = fixture.published_ids();
    assert_eq!(
        nodes.into_iter().cloned().collect::<BTreeSet<_>>(),
        published.nodes
    );
    assert_eq!(page.edges_visited, published.supports.len().to_string());
    let supports = page
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Support { link_json, .. } => Some(
                serde_json::from_str::<EvidenceSupportLink>(link_json)
                    .unwrap()
                    .id,
            ),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(supports.len(), published.supports.len());
    assert_eq!(
        supports.into_iter().collect::<BTreeSet<_>>(),
        published.supports
    );
}

#[test]
fn depth_limit_and_page_byte_budget_report_real_boundaries_without_skipping_results() {
    let fixture = Fixture::new();
    let first_target = fixture.facts[0].definition().subject.clone();
    let second_target = fixture.facts[1].definition().subject.clone();
    fixture.metadata_fact(
        "control-cycle",
        fixture.source(),
        first_target.clone(),
        LineageRelationKind::DeploymentControl,
    );
    fixture.metadata_fact(
        "deeper-control",
        first_target,
        second_target,
        LineageRelationKind::DeploymentControl,
    );
    let mut query = request(&fixture.source());
    query.direction = Direction::Reverse;
    query.max_depth = 1;
    query.include_execution = false;
    let service = EvidenceLineageService::new();
    let active = fixture.active();
    let page = service.get(&active, &query).unwrap();
    assert!(page.stop_reasons.contains(&Reason::DepthLimit));
    assert!(page
        .entries
        .iter()
        .all(|entry| !matches!(entry, Entry::Node { depth, .. } if *depth > 1)));
    query.page_bytes = 1;
    assert!(matches!(
        service.get(&active, &query),
        Err(Error::PageBudget)
    ));
    query.page_bytes = 4096;
    let mut saw_bytes = false;
    for _ in 0..32 {
        let page = service.get(&active, &query).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= query.page_bytes as usize);
        saw_bytes |= page.stop_reasons.contains(&Reason::PageBytes);
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert!(query.cursor.is_none());
    assert!(saw_bytes);
}

#[test]
fn deleted_sources_keep_historical_facts_without_reopening_evidence() {
    let fixture = Fixture::new();
    let active = fixture.active();
    let service = EvidenceLineageService::new();
    let query = request(&fixture.fact_reference(0));
    let before = service.get(&active, &query).unwrap();
    std::fs::remove_file(fixture.runtime.root.path().join("lineage-query-raw.raw")).unwrap();
    let without_file = service.get(&active, &query).unwrap();
    assert_eq!(before, without_file);
    DataSourceRepo::new(&fixture.runtime.connection)
        .delete_cascade_with_audit(
            &domain::DataSourceId(fixture.capture.source.source_id.clone()),
            "{}",
        )
        .unwrap();
    let historical = service.get(&active, &query).unwrap();
    assert!(historical
        .entries
        .iter()
        .any(|entry| matches!(entry, Entry::Fact { .. })));
    let availability = historical
        .entries
        .iter()
        .find_map(|entry| match entry {
            Entry::Node {
                availability_json, ..
            } => Some(serde_json::from_str::<EvidenceAvailability>(availability_json).unwrap()),
            _ => None,
        })
        .unwrap();
    assert!(availability
        .gaps()
        .iter()
        .any(|gap| { gap.reason() == domain::evidence_lineage::UnavailableReason::SourceDeleted }));
}

#[test]
fn public_facts_keep_canonical_identity_without_exposing_arbitrary_payload() {
    let fixture = Fixture::new();
    let mut definition = fixture.facts[0].definition().clone();
    definition.logical_key = "private-metadata".into();
    definition.payload = serde_json::json!({
        "sourcePath": fixture.runtime.root.path(),
        "password": "query-does-not-publish-this-secret",
    });
    let version = domain::evidence_lineage::AssertionSemanticVersion::new(definition).unwrap();
    EvidenceLineageRepo::new(&fixture.runtime.connection)
        .publish(&AssertionPublication {
            version: &version,
            relation: LineageRelationKind::RequiredInput,
            head: HeadExpectation::Absent,
            actor_id: "system",
            projections: &[],
        })
        .unwrap();
    let page: EvidenceLineagePageDto = EvidenceLineageService::new()
        .get(
            &fixture.active(),
            &request(&EvidenceRef::assertion(version.identity().clone()).unwrap()),
        )
        .unwrap();
    let encoded = serde_json::to_string(&page).unwrap();
    assert!(!encoded.contains("query-does-not-publish-this-secret"));
    assert!(!encoded.contains(fixture.runtime.root.path().to_str().unwrap()));
}

#[test]
fn exact_relation_filters_and_execution_selection_use_the_persisted_records() {
    let fixture = Fixture::new();
    fixture.metadata_fact(
        "control-filter",
        fixture.facts[0].definition().subject.clone(),
        fixture.source(),
        LineageRelationKind::DeploymentControl,
    );
    let mut query = request(&fixture.source());
    query.direction = Direction::Forward;
    query.include_execution = false;
    query.relations = vec![Relation::DeploymentControl];
    let service = EvidenceLineageService::new();
    let active = fixture.active();
    let page = service.get(&active, &query).unwrap();
    let links = page
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Support { link_json, .. } => {
                Some(serde_json::from_str::<EvidenceSupportLink>(link_json).unwrap())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].relation, LineageRelationKind::DeploymentControl);
    assert!(page
        .entries
        .iter()
        .all(|entry| !matches!(entry, Entry::Execution { .. })));
    query.subject_json = r#"{"kind":"source_revision","sourcePath":"unauthorized"}"#.into();
    assert!(matches!(
        service.get(&active, &query),
        Err(Error::InvalidRequest)
    ));
}

#[test]
fn modified_snapshot_anchor_is_rejected_without_exposing_database_details() {
    let fixture = Fixture::new();
    let active = fixture.active();
    let service = EvidenceLineageService::new();
    let mut query = request(&fixture.source());
    query.direction = Direction::Forward;
    query.page_size = 1;
    let first = service.get(&active, &query).unwrap();
    query.cursor = first.next_cursor;
    assert!(query.cursor.is_some());
    fixture
        .runtime
        .connection
        .execute(
            "UPDATE forensic_ledger SET entry_hash=?1 WHERE case_id=?2 AND sequence=?3",
            rusqlite::params![
                "0".repeat(64),
                fixture.runtime.case_id.0,
                first.high_water.parse::<u64>().unwrap(),
            ],
        )
        .unwrap();
    let error = service.get(&active, &query).unwrap_err();
    assert!(matches!(error, Error::SnapshotChanged));
    let command = transport::CommandError::from_typed_service_error(error);
    assert_eq!(command.code, "LINEAGE_QUERY_SNAPSHOT_CHANGED");
    assert_eq!(command.category, "security");
    assert!(command.details.is_none());
    assert!(!command
        .message
        .contains(fixture.runtime.root.path().to_str().unwrap()));
}

#[test]
fn reverse_pages_preserve_every_registered_parent_and_their_joint_support_group() {
    let fixture = Fixture::new();
    let second = fixture
        .runtime
        .source("second-lineage-parent", b"actual second parent content");
    let third = fixture
        .runtime
        .source("third-lineage-parent", b"actual third parent content");
    let parents = vec![
        fixture.source(),
        EvidenceRef::source_revision(second.source).unwrap(),
        EvidenceRef::source_revision(third.source).unwrap(),
    ];
    let version = fixture.metadata_fact_with_inputs(
        "joint-registered-parents",
        fixture.facts[0].definition().subject.clone(),
        parents.clone(),
        LineageRelationKind::RequiredInput,
    );
    let active = fixture.active();
    let service = EvidenceLineageService::new();
    let mut query = request(&EvidenceRef::assertion(version.identity().clone()).unwrap());
    query.page_size = 1;
    query.max_edges = 1;
    let mut observed = BTreeSet::new();
    let mut groups = BTreeSet::new();
    for _ in 0..32 {
        let page = service.get(&active, &query).unwrap();
        for entry in page.entries {
            if let Entry::Support { link_json, .. } = entry {
                let link: EvidenceSupportLink = serde_json::from_str(&link_json).unwrap();
                assert!(link.required);
                assert_eq!(&link.assertion, version.identity());
                observed.insert(serde_json::to_string(&link.input).unwrap());
                groups.insert(link.group_id.unwrap());
            }
        }
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert!(query.cursor.is_none());
    assert_eq!(groups.len(), 1);
    assert_eq!(
        observed,
        parents
            .iter()
            .map(|reference| serde_json::to_string(reference).unwrap())
            .collect(),
    );
}

#[test]
fn querying_facts_does_not_execute_a_queued_projection_or_change_case_storage() {
    let fixture = Fixture::new();
    let projections = [
        persistence_sqlite::repositories::evidence_lineage_repo::ProjectionRequest {
            projection: "case-graph-v1".into(),
        },
    ];
    let repo = EvidenceLineageRepo::new(&fixture.runtime.connection);
    let published = repo
        .publish(&AssertionPublication {
            version: &fixture.facts[0],
            relation: LineageRelationKind::RequiredInput,
            head: HeadExpectation::Preserve,
            actor_id: "system",
            projections: &projections,
        })
        .unwrap();
    let id = &published.projection_intent_ids[0];
    let intent = repo
        .projection_intent(&fixture.runtime.case_id.0, id)
        .unwrap()
        .unwrap();
    let before: (u64, u64) = fixture
        .runtime
        .connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM forensic_ledger),
                    (SELECT COUNT(*) FROM lineage_projection_intents)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    EvidenceLineageService::new()
        .get(&fixture.active(), &request(&fixture.fact_reference(0)))
        .unwrap();
    let after: (u64, u64) = fixture
        .runtime
        .connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM forensic_ledger),
                    (SELECT COUNT(*) FROM lineage_projection_intents)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(after, before);
    assert_eq!(
        repo.projection_intent(&fixture.runtime.case_id.0, id)
            .unwrap(),
        Some(intent),
    );
}
