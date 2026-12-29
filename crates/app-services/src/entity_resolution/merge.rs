use unicode_normalization::UnicodeNormalization;

/// Canonicalizes entity graph node labels and extracts entity types from tags.
pub struct EntityMergeEngine;

impl EntityMergeEngine {
    pub fn canonicalize_entity(value: &str, entity_type: &str) -> String {
        canonicalize_entity(value, entity_type)
    }

    pub fn entity_type_from_tags(tags: &[String]) -> String {
        tags.iter()
            .find(|tag| tag.as_str() != "entity")
            .cloned()
            .unwrap_or_else(|| "unknown".to_string())
    }
}

fn canonicalize_entity(value: &str, entity_type: &str) -> String {
    let mut canonical: String = value.trim().to_lowercase().nfkd().collect();
    let prefixes: &[&str] = match entity_type {
        "person" | "email" => &["mailto:"],
        "account" => &["sid:"],
        _ => &[],
    };
    for prefix in prefixes {
        if let Some(stripped) = canonical.strip_prefix(prefix) {
            canonical = stripped.to_string();
            break;
        }
    }
    canonical
}
