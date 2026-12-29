use super::*;

#[test]
fn case_meta_round_trips_serde() {
    let case = CaseMeta {
        id: CaseId("test-123".to_string()),
        name: "Test Case".to_string(),
        number: Some("2024-001".to_string()),
        examiner: Some("John Doe".to_string()),
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    let json = serde_json::to_string(&case).unwrap();
    let decoded: CaseMeta = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.id, case.id);
    assert_eq!(decoded.name, "Test Case");
    assert_eq!(decoded.number.as_deref(), Some("2024-001"));
    assert_eq!(decoded.examiner.as_deref(), Some("John Doe"));
}
