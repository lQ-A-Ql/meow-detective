use std::collections::BTreeSet;

use domain::analysis_query::PlatformCoverageDto;

use super::artifact_family_platform::{classify_artifact_family, ArtifactFamilyPlatform};
use crate::artifact_service::SourceArtifactFamilyCount;

pub(super) fn platform_coverage(counts: Vec<SourceArtifactFamilyCount>) -> PlatformCoverageDto {
    let mut windows = BTreeSet::new();
    let mut linux = BTreeSet::new();
    let mut cross = BTreeSet::new();
    let mut unknown = BTreeSet::new();
    let mut observed = BTreeSet::new();

    for count in counts {
        observed.insert(count.family.clone());
        let platform = classify_artifact_family(&count.family);
        match platform {
            ArtifactFamilyPlatform::Windows if platform.matches(count.platform) => {
                windows.insert(count.family);
            }
            ArtifactFamilyPlatform::Linux if platform.matches(count.platform) => {
                linux.insert(count.family);
            }
            ArtifactFamilyPlatform::CrossPlatform => {
                cross.insert(count.family);
            }
            ArtifactFamilyPlatform::Unknown => {
                unknown.insert(count.family);
            }
            expected => tracing::warn!(
                data_source_id = %count.data_source_id.0,
                persisted_platform = %count.platform,
                artifact_family = %count.family,
                expected_platform = expected.as_str(),
                artifact_count = count.count,
                "artifact family conflicts with persisted data-source platform"
            ),
        }
    }

    PlatformCoverageDto {
        windows_artifact_families: windows.len() as u32,
        linux_artifact_families: linux.len() as u32,
        cross_platform_artifact_families: cross.len() as u32,
        unknown_artifact_families: unknown.len() as u32,
        total_families: observed.len() as u32,
        windows_families: windows.into_iter().collect(),
        linux_families: linux.into_iter().collect(),
        cross_platform_families: cross.into_iter().collect(),
        unknown_families: unknown.into_iter().collect(),
    }
}
