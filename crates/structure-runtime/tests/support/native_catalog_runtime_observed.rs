use super::runtime_api as structure_runtime;
use domain::{structure::AcquisitionId, DataSourceKind, DataSourcePlatform};
use import_core::catalog::build_native_catalog;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::prepare_import_source_config_with_kind;
use structure_runtime::structure_runtime::NativeCatalogInput;

use super::catalog_fixture::Fixture;

impl Fixture {
    pub fn observed_directory(&mut self, name: &str) -> NativeCatalogInput {
        self.observed_directory_with_files(name, &[("evidence.txt", b"actual namespace evidence")])
    }

    pub fn observed_directory_with_files(
        &mut self,
        name: &str,
        files: &[(&str, &[u8])],
    ) -> NativeCatalogInput {
        let path = self.root.path().join(name);
        std::fs::create_dir(&path).unwrap();
        for (name, bytes) in files {
            let file = path.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
        let config = prepare_import_source_config_with_kind(
            path.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::LogicalDirectory),
        )
        .unwrap();
        let source = evidence_access::datasource_service::attach_data_source_with_storage(
            &self.connection,
            &self.case_id,
            name,
            &path,
            DataSourceKind::LogicalDirectory,
            DataSourcePlatform::Linux,
            None,
        )
        .unwrap();
        let result = build_native_catalog(NativeCatalogRequest {
            connection: &mut self.connection,
            case_root: self.root.path(),
            case_id: &self.case_id,
            source: &source,
            job_id: &self.job_id,
            import_config: config.clone(),
            input_policy: CatalogInputPolicy::Observe(AcquisitionId(source.id.0.clone())),
            cancel: &self.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        })
        .unwrap();
        NativeCatalogInput {
            capture: result.capture,
            import_config: config,
            job_id: self.job_id.clone(),
            max_import_workers: None,
        }
    }
}
