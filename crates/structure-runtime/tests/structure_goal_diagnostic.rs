use domain::structure::{ResourceKind, StructureGoalFailure, TargetFailure};
use structure_runtime::structure_run_query_service::goal_diagnostic::project;
use transport::dto::{StructureGoalDiagnosticDto, StructureGoalTargetDiagnosticDto};

#[test]
fn diagnostic_preserves_full_u64_resource_values_as_canonical_strings() {
    let diagnostic = project(&StructureGoalFailure::Target {
        failure: TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required: u64::MAX,
            limit: u64::MAX - 1,
        },
    })
    .unwrap();
    let json = serde_json::to_value(&diagnostic).unwrap();
    assert_eq!(json["failure"]["required"], "18446744073709551615");
    assert_eq!(json["failure"]["limit"], "18446744073709551614");
    assert_eq!(
        serde_json::from_value::<StructureGoalDiagnosticDto>(json).unwrap(),
        diagnostic
    );
    assert!(matches!(
        diagnostic,
        StructureGoalDiagnosticDto::Target {
            failure: StructureGoalTargetDiagnosticDto::ResourceLimit { .. }
        }
    ));
}

#[test]
fn diagnostic_accepts_only_known_producers_and_closed_fields() {
    assert!(project(&StructureGoalFailure::MissingProducer {
        producer_id: "C:\\private\\evidence.raw".into(),
    })
    .is_err());
    let diagnostic = project(&StructureGoalFailure::MissingProducer {
        producer_id: "native-processing/process-timeline".into(),
    })
    .unwrap();
    let mut json = serde_json::to_value(&diagnostic).unwrap();
    json["message"] = "unexpected text".into();
    assert!(serde_json::from_value::<StructureGoalDiagnosticDto>(json).is_err());
    for malformed in ["01", "18446744073709551616", "-1", "1.0"] {
        let json = serde_json::json!({
            "kind":"target",
            "failure":{"kind":"resource_limit","resource":"bytes","required":malformed,"limit":"0"},
        });
        assert!(serde_json::from_value::<StructureGoalDiagnosticDto>(json).is_err());
    }
}
