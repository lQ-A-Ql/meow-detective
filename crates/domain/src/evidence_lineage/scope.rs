use serde::{Deserialize, Deserializer, Serialize};

use crate::structure::ByteRangeSet;

use super::{validation, EvidenceLineageError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceScopeKind {
    Subject,
    Bytes,
    Namespace,
    Keys,
    Events,
    Runtime,
    Relation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct EvidenceScope(ScopeRecord);

impl EvidenceScope {
    pub fn subject() -> Self {
        Self(ScopeRecord::Subject {})
    }

    pub fn bytes(ranges: ByteRangeSet) -> Result<Self, EvidenceLineageError> {
        Self::checked(ScopeRecord::Bytes { ranges })
    }

    pub fn namespace(
        name: impl Into<String>,
        selector_sha256: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(ScopeRecord::Namespace {
            name: name.into(),
            selector_sha256: selector_sha256.into(),
        })
    }

    pub fn keys(
        name: impl Into<String>,
        selector_sha256: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(ScopeRecord::Keys {
            name: name.into(),
            selector_sha256: selector_sha256.into(),
        })
    }

    pub fn events(
        name: impl Into<String>,
        selector_sha256: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(ScopeRecord::Events {
            name: name.into(),
            selector_sha256: selector_sha256.into(),
        })
    }

    pub fn runtime(
        name: impl Into<String>,
        selector_sha256: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(ScopeRecord::Runtime {
            name: name.into(),
            selector_sha256: selector_sha256.into(),
        })
    }

    pub fn relation(predicate: impl Into<String>) -> Result<Self, EvidenceLineageError> {
        Self::checked(ScopeRecord::Relation {
            predicate: predicate.into(),
        })
    }

    pub fn kind(&self) -> EvidenceScopeKind {
        match &self.0 {
            ScopeRecord::Subject {} => EvidenceScopeKind::Subject,
            ScopeRecord::Bytes { .. } => EvidenceScopeKind::Bytes,
            ScopeRecord::Namespace { .. } => EvidenceScopeKind::Namespace,
            ScopeRecord::Keys { .. } => EvidenceScopeKind::Keys,
            ScopeRecord::Events { .. } => EvidenceScopeKind::Events,
            ScopeRecord::Runtime { .. } => EvidenceScopeKind::Runtime,
            ScopeRecord::Relation { .. } => EvidenceScopeKind::Relation,
        }
    }

    pub fn ranges(&self) -> Option<&ByteRangeSet> {
        match &self.0 {
            ScopeRecord::Bytes { ranges } => Some(ranges),
            _ => None,
        }
    }

    pub fn name(&self) -> Option<&str> {
        match &self.0 {
            ScopeRecord::Namespace { name, .. }
            | ScopeRecord::Keys { name, .. }
            | ScopeRecord::Events { name, .. }
            | ScopeRecord::Runtime { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn predicate(&self) -> Option<&str> {
        match &self.0 {
            ScopeRecord::Relation { predicate } => Some(predicate),
            _ => None,
        }
    }

    pub fn selector_sha256(&self) -> Option<&str> {
        match &self.0 {
            ScopeRecord::Namespace {
                selector_sha256, ..
            }
            | ScopeRecord::Keys {
                selector_sha256, ..
            }
            | ScopeRecord::Events {
                selector_sha256, ..
            }
            | ScopeRecord::Runtime {
                selector_sha256, ..
            } => Some(selector_sha256),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        match &self.0 {
            ScopeRecord::Subject {} => Ok(()),
            ScopeRecord::Bytes { ranges } => Ok(ranges.validate()?),
            ScopeRecord::Namespace {
                name,
                selector_sha256,
            }
            | ScopeRecord::Keys {
                name,
                selector_sha256,
            }
            | ScopeRecord::Events {
                name,
                selector_sha256,
            }
            | ScopeRecord::Runtime {
                name,
                selector_sha256,
            } => {
                validation::text(name, "scope_name")?;
                validation::digest(selector_sha256, "scope_selector_sha256")
            }
            ScopeRecord::Relation { predicate } => validation::text(predicate, "predicate"),
        }
    }

    fn checked(record: ScopeRecord) -> Result<Self, EvidenceLineageError> {
        let value = Self(record);
        value.validate()?;
        Ok(value)
    }
}

impl<'de> Deserialize<'de> for EvidenceScope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::checked(ScopeRecord::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "space",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum ScopeRecord {
    Subject {},
    Bytes {
        ranges: ByteRangeSet,
    },
    Namespace {
        name: String,
        selector_sha256: String,
    },
    Keys {
        name: String,
        selector_sha256: String,
    },
    Events {
        name: String,
        selector_sha256: String,
    },
    Runtime {
        name: String,
        selector_sha256: String,
    },
    Relation {
        predicate: String,
    },
}
