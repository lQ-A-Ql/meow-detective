use serde::{Deserialize, Serialize};

use crate::structure::canonical_identity_digest;

use super::{validation, EvidenceLineageError, EvidenceRef, LineageBudget, LineageCursor};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineageDirection {
    Forward,
    Reverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineageRelationKind {
    ContentDependency,
    RequiredInput,
    SelectedReplica,
    NativeRecovery,
    Observation,
    DeploymentControl,
    Corroboration,
    Conflict,
}

impl LineageRelationKind {
    pub fn requires_input(self) -> bool {
        matches!(
            self,
            Self::ContentDependency
                | Self::RequiredInput
                | Self::SelectedReplica
                | Self::NativeRecovery
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "SnapshotRecord")]
pub struct LineageSnapshot {
    case_id: String,
    manifest_sha256: String,
    high_water: u64,
}

impl LineageSnapshot {
    pub fn new(
        case_id: impl Into<String>,
        manifest_sha256: impl Into<String>,
        high_water: u64,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            case_id: case_id.into(),
            manifest_sha256: manifest_sha256.into(),
            high_water,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn case_id(&self) -> &str {
        &self.case_id
    }

    pub fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    pub fn high_water(&self) -> u64 {
        self.high_water
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        validation::text(&self.case_id, "case_id")?;
        validation::digest(&self.manifest_sha256, "manifest_sha256")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "OptionsRecord")]
pub struct LineageQueryOptions {
    direction: LineageDirection,
    relations: Vec<LineageRelationKind>,
    budget: LineageBudget,
    include_execution: bool,
    include_verification: bool,
}

impl LineageQueryOptions {
    pub fn new(
        direction: LineageDirection,
        relations: Vec<LineageRelationKind>,
        budget: LineageBudget,
        include_execution: bool,
        include_verification: bool,
    ) -> Result<Self, EvidenceLineageError> {
        budget.validate()?;
        Ok(Self {
            direction,
            relations: validation::canonical_set(relations, 8, "relation_filters")?,
            budget,
            include_execution,
            include_verification,
        })
    }

    pub fn direction(&self) -> LineageDirection {
        self.direction
    }

    /// An empty filter includes every supported relation kind.
    pub fn relations(&self) -> &[LineageRelationKind] {
        &self.relations
    }

    pub fn budget(&self) -> LineageBudget {
        self.budget
    }

    pub fn include_execution(&self) -> bool {
        self.include_execution
    }

    pub fn include_verification(&self) -> bool {
        self.include_verification
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "QueryRecord")]
pub struct LineageQuery {
    subject: EvidenceRef,
    options: LineageQueryOptions,
    snapshot: LineageSnapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<LineageCursor>,
}

impl LineageQuery {
    pub fn new(
        subject: EvidenceRef,
        options: LineageQueryOptions,
        snapshot: LineageSnapshot,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            subject,
            options,
            snapshot,
            cursor: None,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn with_cursor(mut self, cursor: LineageCursor) -> Result<Self, EvidenceLineageError> {
        cursor.validate_for(&self)?;
        self.cursor = Some(cursor);
        Ok(self)
    }

    pub fn subject(&self) -> &EvidenceRef {
        &self.subject
    }

    pub fn options(&self) -> &LineageQueryOptions {
        &self.options
    }

    pub fn snapshot(&self) -> &LineageSnapshot {
        &self.snapshot
    }

    pub fn cursor(&self) -> Option<&LineageCursor> {
        self.cursor.as_ref()
    }

    pub fn fingerprint(&self) -> Result<String, EvidenceLineageError> {
        self.validate_fields()?;
        Ok(canonical_identity_digest(
            "evidence-lineage-query-v1",
            &(&self.subject, &self.options, &self.snapshot),
        )?)
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.validate_fields()?;
        if let Some(cursor) = &self.cursor {
            cursor.validate_for(self)?;
        }
        Ok(())
    }

    fn validate_fields(&self) -> Result<(), EvidenceLineageError> {
        self.subject.validate()?;
        self.snapshot.validate()?;
        validation::same_case(self.snapshot.case_id(), self.subject.case_id())?;
        self.options.budget.validate()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SnapshotRecord {
    case_id: String,
    manifest_sha256: String,
    high_water: u64,
}

impl TryFrom<SnapshotRecord> for LineageSnapshot {
    type Error = EvidenceLineageError;

    fn try_from(record: SnapshotRecord) -> Result<Self, Self::Error> {
        Self::new(record.case_id, record.manifest_sha256, record.high_water)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OptionsRecord {
    direction: LineageDirection,
    relations: Vec<LineageRelationKind>,
    budget: LineageBudget,
    include_execution: bool,
    include_verification: bool,
}

impl TryFrom<OptionsRecord> for LineageQueryOptions {
    type Error = EvidenceLineageError;

    fn try_from(record: OptionsRecord) -> Result<Self, Self::Error> {
        Self::new(
            record.direction,
            record.relations,
            record.budget,
            record.include_execution,
            record.include_verification,
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QueryRecord {
    subject: EvidenceRef,
    options: LineageQueryOptions,
    snapshot: LineageSnapshot,
    cursor: Option<LineageCursor>,
}

impl TryFrom<QueryRecord> for LineageQuery {
    type Error = EvidenceLineageError;

    fn try_from(record: QueryRecord) -> Result<Self, Self::Error> {
        let value = Self {
            subject: record.subject,
            options: record.options,
            snapshot: record.snapshot,
            cursor: record.cursor,
        };
        value.validate()?;
        Ok(value)
    }
}
