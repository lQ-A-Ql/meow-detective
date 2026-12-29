use app_services::analysis::EntityMergeEngine;

#[test]
fn canonicalize_entity_strips_known_prefixes_and_normalizes() {
    assert_eq!(
        EntityMergeEngine::canonicalize_entity("sid:S-1-5-21-1", "account"),
        "s-1-5-21-1"
    );
    assert_eq!(
        EntityMergeEngine::canonicalize_entity(" MailTo:Alice@Example.COM ", "email"),
        "alice@example.com"
    );
    assert_eq!(
        EntityMergeEngine::entity_type_from_tags(&["entity".to_string(), "person".to_string()]),
        "person"
    );
}
