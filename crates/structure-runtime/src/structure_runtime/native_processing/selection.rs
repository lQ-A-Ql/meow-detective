use std::collections::BTreeSet;

use import_core::native_processing_service::NativeProcessingKind;

use super::super::{goal_requirements::validate_analysis_profiles, RuntimeError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeProcessingSelection {
    All,
    Artifacts,
    Plugins,
    Search,
    Timeline,
}

impl NativeProcessingSelection {
    pub fn profile_id(self) -> &'static str {
        match self {
            Self::All => "native-import",
            Self::Artifacts => "native-artifacts",
            Self::Plugins => "native-plugins",
            Self::Search => "native-search",
            Self::Timeline => "native-timeline",
        }
    }

    pub fn from_profiles(profiles: &BTreeSet<String>) -> Result<Option<Self>, RuntimeError> {
        Ok(validate_analysis_profiles(&BTreeSet::new(), profiles)?.native)
    }

    pub(in crate::structure_runtime) fn kinds(self) -> &'static [NativeProcessingKind] {
        match self {
            Self::All => &[
                NativeProcessingKind::Graph,
                NativeProcessingKind::Platform,
                NativeProcessingKind::Artifacts,
                NativeProcessingKind::Search,
                NativeProcessingKind::Timeline,
                NativeProcessingKind::Android,
            ],
            Self::Artifacts => &[
                NativeProcessingKind::Artifacts,
                NativeProcessingKind::Android,
            ],
            Self::Plugins => &[NativeProcessingKind::Plugins],
            Self::Search => &[NativeProcessingKind::Search],
            Self::Timeline => &[NativeProcessingKind::Timeline],
        }
    }
}
