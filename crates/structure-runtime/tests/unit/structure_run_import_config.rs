use std::path::PathBuf;

use domain::{
    structure::{StructureImportSetMember, StructureSourceImportOptions},
    DataSource, DataSourceId, DataSourceKind, DataSourcePlatform, DataSourceProvenance,
};
use import_core::pipeline::ImportSetMemberConfig;
use import_core::pipeline::ImportSourceMode;

use super::import_config;
use crate::structure_run_service::StructureRunServiceError;

#[test]
fn catalog_input_mapping_preserves_registered_and_nested_source_settings() {
    for (kind, mode) in [
        (
            DataSourceKind::Raw,
            ImportSourceMode::Image {
                staging_kind: "Raw",
            },
        ),
        (
            DataSourceKind::NestedRange,
            ImportSourceMode::Image {
                staging_kind: "NestedRange",
            },
        ),
    ] {
        let source = source(kind);
        let settings = StructureSourceImportOptions {
            source_id: source.id.0.clone(),
            source_kind: source.kind.clone(),
            platform: DataSourcePlatform::Linux,
            profile: Some("linux-metadata".into()),
            import_set: Some(StructureImportSetMember {
                id: "evidence-set".into(),
                index: 1,
                count: 3,
            }),
        };
        let config = import_config(&source, &settings).unwrap();
        assert_eq!(config.source_path, source.source_path);
        assert_eq!(config.source_name, source.name);
        assert_eq!(config.kind, source.kind);
        assert_eq!(config.platform, DataSourcePlatform::Linux);
        assert_eq!(config.profile, settings.profile);
        assert_eq!(config.mode, mode);
        assert_eq!(
            config.source_path_display,
            if source.kind == DataSourceKind::NestedRange {
                source.name.clone()
            } else {
                source.source_path.display().to_string()
            }
        );
        assert_eq!(config.existing_data_source_id, Some(source.id));
        assert_eq!(
            config.import_set,
            Some(ImportSetMemberConfig {
                import_set_id: "evidence-set".into(),
                member_index: 1,
                member_count: 3,
            })
        );
        assert!(config.collection_plan.is_none());
        assert!(config.prepared_probe.is_none());
    }
}

#[test]
fn catalog_input_mapping_preserves_invalid_request_for_unsupported_sources() {
    for (kind, platform) in [
        (DataSourceKind::CephFs, DataSourcePlatform::Linux),
        (DataSourceKind::Raw, DataSourcePlatform::Unknown),
        (DataSourceKind::AndroidSparse, DataSourcePlatform::Linux),
    ] {
        let source = source(kind);
        let settings = StructureSourceImportOptions {
            source_id: source.id.0.clone(),
            source_kind: source.kind.clone(),
            platform,
            profile: None,
            import_set: None,
        };
        assert!(matches!(
            import_config(&source, &settings),
            Err(StructureRunServiceError::InvalidRequest)
        ));
    }
}

fn source(kind: DataSourceKind) -> DataSource {
    DataSource {
        id: DataSourceId("catalog-input".into()),
        name: "Catalog input".into(),
        kind,
        source_path: PathBuf::from("catalog-input.raw"),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    }
}
