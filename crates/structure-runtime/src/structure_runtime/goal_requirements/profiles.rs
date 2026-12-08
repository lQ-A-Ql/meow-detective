use std::collections::BTreeSet;

use domain::structure::StructureGoal;

use super::super::{native_processing::NativeProcessingSelection, LayerAnalysisProfile};

#[derive(Debug, Clone)]
pub struct AnalysisRegistrationRequirements {
    pub native: Option<NativeProcessingSelection>,
    pub layers: Vec<LayerAnalysisProfile>,
}

#[derive(Debug, thiserror::Error)]
pub enum AnalysisProfileError {
    #[error("unknown structure analysis profile: {profile_id}")]
    UnknownProfile { profile_id: String },
    #[error("native processing profiles are mutually exclusive")]
    ConflictingNativeProfiles,
    #[error("analysis requires an explicit profile")]
    MissingProfile,
}

pub fn validate_analysis_profiles(
    goals: &BTreeSet<StructureGoal>,
    profiles: &BTreeSet<String>,
) -> Result<AnalysisRegistrationRequirements, AnalysisProfileError> {
    let mut native = None;
    let mut layers = Vec::new();
    for id in profiles {
        let selection = match id.as_str() {
            "native-import" => Some(NativeProcessingSelection::All),
            "native-artifacts" => Some(NativeProcessingSelection::Artifacts),
            "native-plugins" => Some(NativeProcessingSelection::Plugins),
            "native-search" => Some(NativeProcessingSelection::Search),
            "native-timeline" => Some(NativeProcessingSelection::Timeline),
            "ceph-osd-metadata" => {
                layers.push(LayerAnalysisProfile::CephOsdMetadata);
                None
            }
            "cephfs-namespace" => {
                layers.push(LayerAnalysisProfile::CephFsNamespace);
                None
            }
            "kubernetes-metadata" => {
                layers.push(LayerAnalysisProfile::KubernetesMetadata);
                None
            }
            "guest-linux-artifacts" => {
                layers.push(LayerAnalysisProfile::GuestLinuxArtifacts);
                None
            }
            _ => {
                return Err(AnalysisProfileError::UnknownProfile {
                    profile_id: id.clone(),
                })
            }
        };
        if let Some(selection) = selection {
            if native.replace(selection).is_some() {
                return Err(AnalysisProfileError::ConflictingNativeProfiles);
            }
        }
    }
    if goals.contains(&StructureGoal::Analyze) && profiles.is_empty() {
        return Err(AnalysisProfileError::MissingProfile);
    }
    if native == Some(NativeProcessingSelection::All) {
        for profile in [
            LayerAnalysisProfile::CephOsdMetadata,
            LayerAnalysisProfile::CephFsNamespace,
            LayerAnalysisProfile::KubernetesMetadata,
        ] {
            if !layers.contains(&profile) {
                layers.push(profile);
            }
        }
    }
    Ok(AnalysisRegistrationRequirements { native, layers })
}
