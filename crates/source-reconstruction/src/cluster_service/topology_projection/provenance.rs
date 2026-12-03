use persistence_sqlite::repositories::provenance_assertion_repo::ProvenanceAssertionRecord;

use super::SourceTopologyFacts;

pub(super) fn collect(facts: &SourceTopologyFacts) -> Vec<ProvenanceAssertionRecord> {
    let source = &facts.capture.source;
    let mut assertions = Vec::new();
    for membership in &facts.memberships {
        assertions.push(ProvenanceAssertionRecord {
            id: format!(
                "topology-membership:{}:{}:{}",
                membership.scope_id, membership.data_source_id, membership.role
            ),
            case_id: source.case_id.clone(),
            subject_domain: "environment".to_string(),
            subject_id: membership.scope_id.clone(),
            relation_kind: "member_of".to_string(),
            source_data_source_id: Some(membership.data_source_id.clone()),
            source_file_id: None,
            confidence: membership.confidence.clone(),
            basis: membership.provenance_json.clone(),
            parser: "linux.topology_projection".to_string(),
            parser_version: "1".to_string(),
            content_digest: None,
            details_json: serde_json::json!({
                "scopeId": membership.scope_id,
                "role": membership.role,
            })
            .to_string(),
        });
    }
    for edge in &facts.edges {
        assertions.push(ProvenanceAssertionRecord {
            id: format!(
                "topology-edge:{}:{}:{}",
                edge.source_scope_id, edge.target_scope_id, edge.edge_kind
            ),
            case_id: source.case_id.clone(),
            subject_domain: "environment".to_string(),
            subject_id: edge.source_scope_id.clone(),
            relation_kind: edge.edge_kind.clone(),
            source_data_source_id: Some(source.source_id.clone()),
            source_file_id: None,
            confidence: edge.confidence.clone(),
            basis: edge.provenance_json.clone(),
            parser: "linux.topology_projection".to_string(),
            parser_version: "1".to_string(),
            content_digest: None,
            details_json: serde_json::json!({"targetScopeId": edge.target_scope_id}).to_string(),
        });
    }
    append_file_assertions(facts, &mut assertions);
    assertions
}

fn append_file_assertions(
    facts: &SourceTopologyFacts,
    assertions: &mut Vec<ProvenanceAssertionRecord>,
) {
    for (scope_id, files) in &facts.scope_file_basis {
        for file in files {
            assertions.push(ProvenanceAssertionRecord {
                id: format!(
                    "topology-file:{scope_id}:{}:{}",
                    file.data_source_id.0, file.id.0
                ),
                case_id: facts.capture.source.case_id.clone(),
                subject_domain: "environment".to_string(),
                subject_id: scope_id.clone(),
                relation_kind: "observed_in".to_string(),
                source_data_source_id: Some(file.data_source_id.0.clone()),
                source_file_id: Some(file.id.0.clone()),
                confidence: "candidate".to_string(),
                basis: "source-local catalog path".to_string(),
                parser: "linux.topology_projection".to_string(),
                parser_version: "1".to_string(),
                content_digest: file.hash_sha256.clone(),
                details_json: serde_json::json!({"path": file.path}).to_string(),
            });
        }
    }
}
