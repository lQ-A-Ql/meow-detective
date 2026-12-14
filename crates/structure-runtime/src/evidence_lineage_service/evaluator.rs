use crate::structure_runtime::{
    native_catalog::NATIVE_CATALOG_VERSION,
    native_discovery::NATIVE_ADAPTER_VERSION,
    native_processing::{NATIVE_PROCESSING_ADAPTER, NATIVE_PROCESSING_VERSION},
    native_topology::{NATIVE_TOPOLOGY_ADAPTER, NATIVE_TOPOLOGY_VERSION},
    LayerAnalysisProfile,
};
use domain::evidence_lineage::{AssertionDefinition, AvailabilityCheck, UnavailableReason};
use import_core::native_processing_service::NativeProcessingKind;

pub(super) fn unavailable(check: AvailabilityCheck<'_>) -> Option<UnavailableReason> {
    match check {
        AvailabilityCheck::Assertion(fact) => assertion(fact),
        AvailabilityCheck::ObjectVersion(version, source) => {
            if version.version_kind != domain::structure::StorageObjectVersionKind::DerivedOutput {
                return None;
            }
            let expected = if version.native_object_id.adapter == "ceph-rbd" {
                source_kernel::derived_source_catalog::catalog_fingerprint(&version.mapping_sha256)
            } else {
                version.id.0.clone()
            };
            (source.metadata_identity.as_deref() != Some(expected.as_str()))
                .then_some(UnavailableReason::NativeVersionChanged)
        }
    }
}

fn assertion(fact: &AssertionDefinition) -> Option<UnavailableReason> {
    let layer = [
        LayerAnalysisProfile::GuestLinuxArtifacts,
        LayerAnalysisProfile::KubernetesMetadata,
        LayerAnalysisProfile::CephFsNamespace,
        LayerAnalysisProfile::CephOsdMetadata,
    ]
    .into_iter()
    .find(|profile| profile.id() == fact.parser_id);
    let expected = match fact.parser_id.as_str() {
        NATIVE_PROCESSING_ADAPTER => NATIVE_PROCESSING_VERSION,
        "native-catalog" => NATIVE_CATALOG_VERSION,
        "registered-source" => "registered-source/2",
        "structured-summary" => "1",
        NATIVE_TOPOLOGY_ADAPTER => NATIVE_TOPOLOGY_VERSION,
        _ if layer.is_some() => layer?.version(),
        id if id.starts_with("native-probe-")
            || id == "native-collection"
            || id == "native-materialize" =>
        {
            NATIVE_ADAPTER_VERSION
        }
        _ => return None,
    };
    if fact.parser_version != expected {
        return Some(UnavailableReason::ParserChanged);
    }
    let policy_current = if fact.parser_id == NATIVE_PROCESSING_ADAPTER {
        let kinds = [
            NativeProcessingKind::Graph,
            NativeProcessingKind::Platform,
            NativeProcessingKind::Artifacts,
            NativeProcessingKind::Plugins,
            NativeProcessingKind::Timeline,
            NativeProcessingKind::Search,
            NativeProcessingKind::Email,
            NativeProcessingKind::Android,
        ];
        kinds
            .iter()
            .filter(|kind| {
                fact.payload["processingKind"]
                    .as_str()
                    .is_none_or(|name| kind.as_str() == name)
            })
            .any(|kind| {
                if matches!(kind, NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins) {
                    [domain::DataSourcePlatform::Windows, domain::DataSourcePlatform::Linux]
                        .into_iter().any(|platform| {
                            fact.policy_version == format!("{}:{}", kind.producer_policy(),
                                analysis_core::analysis_service::AnalysisSourceReadRuntime::default()
                                    .plugin_policy_identity(platform))
                        })
                } else {
                    kind.producer_policy() == fact.policy_version
                }
            })
    } else if fact.parser_id == "registered-source" {
        fact.policy_version == evidence_access::structure_access::REGISTERED_READ_POLICY
    } else if fact.parser_id == "structured-summary" {
        fact.policy_version == "report-scope-v1"
    } else {
        fact.policy_version == expected
    };
    if !policy_current {
        return Some(UnavailableReason::PolicyChanged);
    }
    for (id, version) in [
        ("extractorId", "extractorVersion"),
        ("eventParserId", "eventParserVersion"),
    ] {
        if let Some(producer) = fact.payload[id].as_str() {
            let builtin = [
                "windows.native.",
                "registry.",
                "image.metadata.",
                "linux.",
                "email.",
                "browser.",
            ]
            .iter()
            .any(|prefix| producer.starts_with(prefix));
            if builtin
                && fact.payload[version].as_str()
                    != Some(analysis_core::analysis_service::producer_version(producer))
            {
                return Some(UnavailableReason::ParserChanged);
            }
        }
    }
    None
}
