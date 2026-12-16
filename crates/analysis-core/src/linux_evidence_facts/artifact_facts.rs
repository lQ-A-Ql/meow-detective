use super::{normalized, parse_hosts_addresses, path_matches, LinuxEvidenceFacts};
use persistence_source::repositories::artifact_repo::ArtifactRepo;
use serde_json::Value;

pub(super) fn collect(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    facts: &mut LinuxEvidenceFacts,
) {
    let result =
        ArtifactRepo::new(connection).visit_by_family(Some("LinuxSystemConfig"), |artifact| {
            project(&artifact.attrs, facts);
            Ok(())
        });
    if let Err(error) = result {
        facts
            .diagnostics
            .push(format!("Linux service facts query failed: {error}"));
    }
}

fn project(attrs: &std::collections::BTreeMap<String, Value>, facts: &mut LinuxEvidenceFacts) {
    let text = |key: &str| attrs.get(key).and_then(Value::as_str).unwrap_or_default();
    let path = text("sourcePath");
    if attrs.contains_key("overlayContext") || normalized(path).contains("/overlay2/") {
        return;
    }
    let kind = text("configKind");
    let line = text("line").trim();
    if kind == "textConfig" && path_matches(path, "etc/hostname") && !line.is_empty() {
        facts.hostname.get_or_insert_with(|| line.into());
    } else if path_matches(path, "etc/hosts") {
        facts
            .addresses
            .extend(parse_hosts_addresses(line, facts.hostname.as_deref()));
    } else if kind == "systemdServiceUnit"
        && !attrs.contains_key("diagnostic")
        && !text("unitFile").is_empty()
    {
        if let Some(name) = text("name")
            .strip_suffix(".service")
            .filter(|name| !name.is_empty())
        {
            facts.services.push(name.into());
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/linux_evidence_facts/artifact_facts.rs"]
mod tests;
