use domain::{
    evidence_lineage::{AssertionDefinition, EvidenceRef},
    structure::SourceCaptureRef,
};
use serde::Deserialize;
use serde_json::Value;

use super::super::{LineageRepoError, LineageRepoResult};

pub(super) struct MemberEvidence {
    payload: Value,
    inputs: Vec<EvidenceRef>,
}

#[derive(Deserialize)]
struct Output {
    parents: Vec<Parent>,
}
#[derive(Deserialize)]
struct Parent {
    capture: SourceCaptureRef,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MdPlan {
    source_content: Vec<SourcePath>,
    members: Vec<Value>,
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

pub(super) fn collect(payload: &Value) -> LineageRepoResult<Vec<MemberEvidence>> {
    let kind = payload
        .pointer("/plan/plan/kind")
        .and_then(Value::as_str)
        .ok_or(LineageRepoError::Binding("native mapping plan"))?;
    if kind != "md" {
        return Ok(vec![]);
    }
    let output: Output = serde_json::from_value(payload.clone())?;
    let plan: MdPlan = serde_json::from_value(
        payload
            .pointer("/plan/plan/plan")
            .ok_or(LineageRepoError::Binding("native MD plan"))?
            .clone(),
    )?;
    let mut evidence = Vec::new();
    for member in plan.members {
        let origin: Origin = serde_json::from_value(member["origin"].clone())?;
        let paths = match origin {
            Origin::Direct { source_path } => vec![source_path],
            Origin::Lvm { identity } => identity
                .pv_sources
                .into_iter()
                .map(|source| source.source_path)
                .collect(),
        };
        let mut inputs = Vec::new();
        for path in paths {
            let index = plan
                .source_content
                .iter()
                .position(|source| source.source_path == path)
                .ok_or(LineageRepoError::Binding("native member source path"))?;
            let parent = output
                .parents
                .get(index)
                .ok_or(LineageRepoError::Binding("native member source"))?;
            let input = EvidenceRef::source_revision(parent.capture.source.clone())?;
            if !inputs.contains(&input) {
                inputs.push(input);
            }
        }
        evidence.push(MemberEvidence {
            payload: member,
            inputs,
        });
    }
    Ok(evidence)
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
