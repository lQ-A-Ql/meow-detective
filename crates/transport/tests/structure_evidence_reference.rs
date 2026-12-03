use serde_json::{json, Value};
use transport::dto::evidence_lineage::{EvidenceLineagePageDto, EvidenceLineageRequestDto};

fn references() -> Vec<Value> {
    let source = json!({"caseId":"case","sourceId":"source","revision":u64::MAX});
    let generation = json!({"sourceRevision":source,"generation":"generation"});
    let mut references = vec![
        json!({"kind":"source_revision","sourceRevision":source}),
        json!({"kind":"observation","sourceRevision":source,"observationId":"observation"}),
        json!({"kind":"object_version","caseId":"case","objectVersionId":"object-version"}),
        json!({"kind":"receipt","receipt":{
            "kind":"snapshot_analysis","generation":generation,"id":"receipt",
        }}),
        json!({"kind":"assertion","identity":{
            "caseId":"case","logicalKey":"assertion",
            "versionId":format!("evidence-assertion-version-v1-{}", "a".repeat(64)),
        }}),
    ];
    for (kind, field) in [
        ("file", "fileEntryId"),
        ("artifact", "artifactId"),
        ("timeline", "timelineEventId"),
        ("finding", "findingId"),
        ("report", "reportId"),
        ("target", "targetId"),
    ] {
        let mut reference = json!({"kind":kind,"generation":generation});
        reference[field] = json!("local-id");
        references.push(reference);
    }
    references
}

#[test]
fn all_evidence_reference_kinds_survive_transport_without_rewriting_native_json() {
    for reference in references() {
        let text = serde_json::to_string_pretty(&reference).unwrap();
        let request_wire = json!({
            "subjectJson": text, "direction":"reverse","relations":["required_input"],
            "maxDepth":8,"maxNodes":32,"maxEdges":64,"pageSize":16,
            "pageBytes":1048576,"includeExecution":true,
        });
        let request: EvidenceLineageRequestDto =
            serde_json::from_value(request_wire.clone()).unwrap();
        request.validate().unwrap();
        assert_eq!(request.subject_json, text);
        assert_eq!(serde_json::to_value(&request).unwrap(), request_wire);
        assert_eq!(
            serde_json::from_str::<EvidenceLineageRequestDto>(
                &serde_json::to_string(&request).unwrap()
            )
            .unwrap(),
            request
        );
        let mut display = json!({
            "referenceJson": text, "kind": reference["kind"], "caseId":"case",
        });
        match reference["kind"].as_str().unwrap() {
            "object_version" => display["objectVersionId"] = reference["objectVersionId"].clone(),
            "assertion" => {
                display["assertionVersionId"] = reference["identity"]["versionId"].clone()
            }
            kind => {
                display["sourceId"] = json!("source");
                display["revision"] = json!(u64::MAX.to_string());
                if kind == "observation" {
                    display["observationId"] = json!("observation");
                } else if kind != "source_revision" {
                    display["generation"] = json!("generation");
                    if kind == "receipt" {
                        display["receiptId"] = json!("receipt");
                    } else {
                        display["localId"] = json!("local-id");
                    }
                }
            }
        }
        let page_wire = json!({
            "subjectJson": text, "manifestSha256":"a".repeat(64),
            "highWater":"18446744073709551615","nodesVisited":"1","edgesVisited":"0",
            "entries":[{
                "kind":"node","referenceJson":text,"depth":0,
                "availabilityJson":r#"{"status":"available"}"#,"linked":true,
                "summary":{"reference":display,"availability":{"status":"available"}},
            }],
            "stopReasons":[],
        });
        let page: EvidenceLineagePageDto = serde_json::from_value(page_wire.clone()).unwrap();
        page.validate().unwrap();
        assert_eq!(serde_json::to_value(&page).unwrap(), page_wire);
        assert_eq!(
            serde_json::from_str::<EvidenceLineagePageDto>(&serde_json::to_string(&page).unwrap())
                .unwrap(),
            page
        );
    }
}
