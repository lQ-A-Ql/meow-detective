use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{text, NativeReadTraceAttempt, NativeReadTraceError, NativeReadTraceKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeReadSelectionBranch {
    Direct,
    ReplicaComparison,
    Xor,
    Raid6P,
    Raid6Q,
    Raid6Pq,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadSelectedInput {
    pub sequence: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadSelection {
    pub branch: NativeReadSelectionBranch,
    pub inputs: Vec<NativeReadSelectedInput>,
}

impl NativeReadSelection {
    pub fn validate(&self, attempt: &NativeReadTraceAttempt) -> Result<(), NativeReadTraceError> {
        if attempt.kind != NativeReadTraceKind::Operation
            || self.inputs.is_empty()
            || self.inputs.len() > 4096
        {
            return Err(NativeReadTraceError::Invalid("selected native inputs"));
        }
        let mut sequences = BTreeSet::new();
        let mut slots = BTreeSet::new();
        for input in &self.inputs {
            text(&input.role)?;
            if input.sequence <= attempt.sequence
                || !sequences.insert(input.sequence)
                || input.slot.is_some_and(|slot| !slots.insert(slot))
            {
                return Err(NativeReadTraceError::Invalid(
                    "selected native input identity",
                ));
            }
        }
        let roles = self
            .inputs
            .iter()
            .map(|input| input.role.as_str())
            .collect::<Vec<_>>();
        let valid = match self.branch {
            NativeReadSelectionBranch::Direct => {
                roles.len() == 1 && matches!(roles[0], "direct" | "data" | "member")
            }
            NativeReadSelectionBranch::ReplicaComparison => {
                roles.iter().all(|role| *role == "replica")
            }
            NativeReadSelectionBranch::Xor | NativeReadSelectionBranch::Raid6P => {
                parity_roles(&roles, "p", false)
            }
            NativeReadSelectionBranch::Raid6Q => parity_roles(&roles, "q", false),
            NativeReadSelectionBranch::Raid6Pq => parity_roles(&roles, "p", true),
        };
        if !valid || self.inputs.iter().any(|input| input.slot.is_none()) {
            return Err(NativeReadTraceError::Invalid("selected native branch"));
        }
        Ok(())
    }
}

fn parity_roles(roles: &[&str], parity: &str, pq: bool) -> bool {
    roles.iter().filter(|role| **role == parity).count() == 1
        && (!pq || roles.iter().filter(|role| **role == "q").count() == 1)
        && roles
            .iter()
            .all(|role| *role == "data" || *role == parity || pq && *role == "q")
}
