use std::collections::BTreeSet;

use domain::{
    structure::{SourceCaptureRef, StructureResourcePolicy},
    DataSourcePlatform,
};
use import_core::processing::ImportAnalysisMode;
use import_core::processing::NativeProcessingKind;
use import_core::processing::TimelineProjectionPolicy;
use serde::{Deserialize, Serialize};

use super::{super::RuntimeError, binding::ProcessingOperation, NativeProcessingInput};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProcessingSettings {
    pub analysis_mode: ImportAnalysisMode,
    pub max_workers: Option<usize>,
    #[serde(with = "projection_policy")]
    pub projection_policy: TimelineProjectionPolicy,
}

impl ProcessingOperation {
    pub(super) fn settings(
        &self,
        capture: &SourceCaptureRef,
        policy: &StructureResourcePolicy,
    ) -> Result<ProcessingSettings, RuntimeError> {
        let input = self.input(capture)?;
        let cpu = usize::try_from(policy.cpu).map_err(|_| RuntimeError::Capacity)?;
        let requested = input.map_or(self.max_workers, |input| input.max_workers);
        if cpu == 0 || requested == Some(0) {
            return Err(RuntimeError::InvalidDefinition);
        }
        Ok(ProcessingSettings {
            analysis_mode: input.map_or(self.analysis_mode, |input| input.analysis_mode),
            max_workers: Some(requested.map_or(cpu, |limit| limit.min(cpu))),
            projection_policy: if self.kind == NativeProcessingKind::Timeline {
                self.projection_policy
            } else {
                TimelineProjectionPolicy::default()
            },
        })
    }

    pub(super) fn platform(
        &self,
        capture: &SourceCaptureRef,
        roles: &BTreeSet<String>,
    ) -> Result<DataSourcePlatform, RuntimeError> {
        if let Some(input) = self.input(capture)? {
            return Ok(input.platform);
        }
        let mut platforms = [
            DataSourcePlatform::Linux,
            DataSourcePlatform::Windows,
            DataSourcePlatform::Android,
            DataSourcePlatform::Unknown,
        ]
        .into_iter()
        .filter(|platform| {
            roles.contains(&format!("native-platform-{}", platform.as_storage_str()))
        });
        let platform = platforms.next().ok_or(RuntimeError::InvalidDefinition)?;
        if platforms.next().is_some() {
            return Err(RuntimeError::InvalidDefinition);
        }
        Ok(platform)
    }

    fn input(
        &self,
        capture: &SourceCaptureRef,
    ) -> Result<Option<&NativeProcessingInput>, RuntimeError> {
        let input = self.inputs.get(&capture.source.source_id);
        if input.is_some_and(|input| input.capture != *capture) {
            return Err(RuntimeError::InvalidRegistration);
        }
        Ok(input)
    }
}

mod projection_policy {
    use import_core::processing::TimelineProjectionPolicy;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Policy {
        #[serde(rename = "workspaceKiB")]
        workspace_kib: u32,
    }

    pub fn serialize<S: Serializer>(
        value: &TimelineProjectionPolicy,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Policy {
            workspace_kib: value.workspace_kib,
        }
        .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<TimelineProjectionPolicy, D::Error> {
        let policy = TimelineProjectionPolicy {
            workspace_kib: Policy::deserialize(deserializer)?.workspace_kib,
        };
        policy.validate().map_err(serde::de::Error::custom)?;
        Ok(policy)
    }
}
