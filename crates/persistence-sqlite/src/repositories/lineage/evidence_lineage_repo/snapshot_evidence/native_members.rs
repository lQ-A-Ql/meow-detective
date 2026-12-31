use std::collections::BTreeMap;

use domain::{
    evidence_lineage::{AssertionDefinition, EvidenceRef},
    structure::{SourceCaptureRef, StorageObjectVersion},
};
use serde::Deserialize;
use serde_json::Value;

use super::super::{LineageRepoError, LineageRepoResult};

pub(super) struct MemberEvidence {
    pub(super) payload: Value,
    pub(super) inputs: Vec<EvidenceRef>,
}

#[derive(Deserialize)]
struct Parent {
    capture: SourceCaptureRef,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourcePath {
    source_path: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Origin {
    Direct { source_path: String },
    Lvm { identity: Identity },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    pv_sources: Vec<SourcePath>,
}

pub(super) fn collect(
    reference: &Value,
    version: &StorageObjectVersion,
) -> LineageRepoResult<Vec<MemberEvidence>> {
    let descriptor = &reference["plan"];
    let kind = descriptor["kind"]
        .as_str()
        .ok_or(LineageRepoError::Binding("native mapping plan"))?;
    if kind != "md" {
        return Ok(vec![]);
    }
    let plan = &descriptor["plan"];
    let contents = plan["sourceContent"]
        .as_array()
        .ok_or(LineageRepoError::Binding("native MD inputs"))?;
    let parents = Vec::<Parent>::deserialize(&reference["parents"])?;
    if parents.len() != contents.len() || parents.len() != version.parent_source_revisions.len() {
        return Err(LineageRepoError::Binding("native MD parent count"));
    }
    let mut expected = version
        .parent_source_revisions
        .iter()
        .map(|source| (source.source_id.as_str(), source))
        .collect::<BTreeMap<_, _>>();
    let mut sources = BTreeMap::new();
    for (content, parent) in contents.iter().zip(parents) {
        let path = input_path(content)?;
        let source = parent.capture.source;
        if expected.remove(source.source_id.as_str()) != Some(&source)
            || sources
                .insert(path, EvidenceRef::source_revision(source)?)
                .is_some()
        {
            return Err(LineageRepoError::Binding("native MD parent"));
        }
    }
    let members = plan["members"]
        .as_array()
        .ok_or(LineageRepoError::Binding("native MD members"))?;
    let mut evidence = Vec::with_capacity(members.len());
    for member in members {
        let origin = Origin::deserialize(&member["origin"])?;
        let paths = match origin {
            Origin::Direct { source_path } => vec![source_path],
            Origin::Lvm { identity } => identity
                .pv_sources
                .into_iter()
                .map(|source| source.source_path)
                .collect(),
        };
        let mut inputs = BTreeMap::new();
        for path in paths {
            let input = sources
                .get(path.as_str())
                .ok_or(LineageRepoError::Binding("native member source path"))?;
            inputs.insert(input.canonical_id()?, input.clone());
        }
        if inputs.is_empty() {
            return Err(LineageRepoError::Binding("native MD member inputs"));
        }
        evidence.push(MemberEvidence {
            payload: member.clone(),
            inputs: inputs.into_values().collect(),
        });
    }
    Ok(evidence)
}

fn input_path(content: &Value) -> LineageRepoResult<&str> {
    let base = content.get("input").unwrap_or(content);
    match (base.get("sourcePath"), base.get("locator")) {
        (Some(Value::String(path)), None) | (None, Some(Value::String(path))) => Ok(path),
        _ => Err(LineageRepoError::Binding("native MD input path")),
    }
}

impl MemberEvidence {
    pub(super) fn matches(&self, fact: &AssertionDefinition) -> bool {
        fact.payload == self.payload
            && fact.fixed_inputs.len() == self.inputs.len()
            && self
                .inputs
                .iter()
                .all(|input| fact.fixed_inputs.contains(input))
    }
}
