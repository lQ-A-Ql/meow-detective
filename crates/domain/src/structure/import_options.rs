use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::StructureInputRef;
use crate::{DataSourceKind, DataSourcePlatform};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StructureImportAnalysisMode {
    #[default]
    MetadataOnly,
    BudgetedContent,
    FullContent,
}

impl StructureImportAnalysisMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MetadataOnly => "metadataOnly",
            Self::BudgetedContent => "budgetedContent",
            Self::FullContent => "fullContent",
        }
    }

    pub fn allows_content(self) -> bool {
        !matches!(self, Self::MetadataOnly)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureImportSetMember {
    pub id: String,
    pub index: u32,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureSourceImportOptions {
    pub source_id: String,
    pub source_kind: DataSourceKind,
    #[serde(
        serialize_with = "serialize_platform",
        deserialize_with = "deserialize_platform"
    )]
    pub platform: DataSourcePlatform,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_set: Option<StructureImportSetMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureImportOptions {
    pub sources: Vec<StructureSourceImportOptions>,
    pub analysis_mode: StructureImportAnalysisMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_import_workers: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_analysis_workers: Option<u32>,
}

impl StructureSourceImportOptions {
    pub fn validate(&self) -> Result<(), StructureImportOptionsError> {
        if self.source_id.trim().is_empty()
            || self.source_id.len() > 1024
            || self.source_id.chars().any(char::is_control)
        {
            return Err(StructureImportOptionsError::Sources);
        }
        if self.platform == DataSourcePlatform::Unknown {
            return Err(StructureImportOptionsError::Platform);
        }
        if matches!(self.source_kind, DataSourceKind::LocalDisk)
            && self.platform != DataSourcePlatform::Windows
            || matches!(self.source_kind, DataSourceKind::AndroidSparse)
                && self.platform != DataSourcePlatform::Android
        {
            return Err(StructureImportOptionsError::SourcePlatform);
        }
        if self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.trim().is_empty() || profile.contains('\0'))
        {
            return Err(StructureImportOptionsError::Profile);
        }
        if let Some(member) = &self.import_set {
            if member.id.trim().is_empty()
                || member.id.chars().any(char::is_control)
                || member.count == 0
                || member.index >= member.count
            {
                return Err(StructureImportOptionsError::ImportSet);
            }
            if self.platform != DataSourcePlatform::Linux
                || !matches!(self.source_kind, DataSourceKind::E01 | DataSourceKind::Raw)
            {
                return Err(StructureImportOptionsError::ImportSetSource);
            }
        }
        Ok(())
    }
}

impl StructureImportOptions {
    pub fn validate(&self) -> Result<(), StructureImportOptionsError> {
        if self.sources.is_empty() || self.sources.len() > 1024 {
            return Err(StructureImportOptionsError::Sources);
        }
        if self.max_import_workers == Some(0) {
            return Err(StructureImportOptionsError::ImportWorkers);
        }
        if self.max_analysis_workers == Some(0) {
            return Err(StructureImportOptionsError::AnalysisWorkers);
        }
        let mut sources = BTreeSet::new();
        let mut sets: BTreeMap<&str, (u32, BTreeSet<u32>)> = BTreeMap::new();
        for source in &self.sources {
            source.validate()?;
            if !sources.insert(source.source_id.as_str()) {
                return Err(StructureImportOptionsError::DuplicateSource);
            }
            if let Some(member) = &source.import_set {
                let (count, indices) = sets
                    .entry(&member.id)
                    .or_insert_with(|| (member.count, BTreeSet::new()));
                if *count != member.count || !indices.insert(member.index) {
                    return Err(StructureImportOptionsError::ImportSet);
                }
            }
        }
        if sets
            .values()
            .any(|(count, indices)| indices.len() != *count as usize)
        {
            return Err(StructureImportOptionsError::ImportSet);
        }
        Ok(())
    }

    pub(super) fn validate_inputs(
        &self,
        inputs: &[StructureInputRef],
    ) -> Result<(), StructureImportOptionsError> {
        self.validate()?;
        let input_sources = inputs
            .iter()
            .map(StructureInputRef::source_id)
            .collect::<BTreeSet<_>>();
        if self
            .sources
            .iter()
            .any(|source| !input_sources.contains(source.source_id.as_str()))
        {
            return Err(StructureImportOptionsError::InputScope);
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureImportOptions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureImportOptions",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            sources: Vec<StructureSourceImportOptions>,
            analysis_mode: StructureImportAnalysisMode,
            max_import_workers: Option<u32>,
            max_analysis_workers: Option<u32>,
        }
        let options = Record::deserialize(deserializer)?;
        options.validate().map_err(serde::de::Error::custom)?;
        Ok(options)
    }
}

fn serialize_platform<S: Serializer>(
    platform: &DataSourcePlatform,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(platform.as_storage_str())
}

fn deserialize_platform<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<DataSourcePlatform, D::Error> {
    let value = String::deserialize(deserializer)?;
    DataSourcePlatform::parse_explicit(&value).map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StructureImportOptionsError {
    #[error("structure import source options are empty or invalid")]
    Sources,
    #[error("structure import source options contain a duplicate source")]
    DuplicateSource,
    #[error("structure import source options refer to an input outside the submission")]
    InputScope,
    #[error("structure import platform must be explicitly supported")]
    Platform,
    #[error("structure import source kind and platform do not match")]
    SourcePlatform,
    #[error("structure import profile is invalid")]
    Profile,
    #[error("structure import set membership is incomplete or inconsistent")]
    ImportSet,
    #[error("structure import set members must be Linux RAW or E01 sources")]
    ImportSetSource,
    #[error("structure import workers must be positive when specified")]
    ImportWorkers,
    #[error("structure import analysis workers must be positive when specified")]
    AnalysisWorkers,
}
