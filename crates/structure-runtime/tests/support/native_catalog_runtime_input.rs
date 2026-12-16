use super::runtime_api as structure_runtime;
use std::collections::BTreeSet;

use domain::{
    structure::{
        AcquisitionId, StructureBootstrapResult, StructureBootstrapSourceKind, StructureGoal,
        StructureInputRef, StructureIntakeRef, StructureSubmission, VersionSelection,
    },
    DataSourceId, DataSourceKind, DataSourcePlatform,
};
use import_core::pipeline::prepare_import_source_config_with_kind;
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::intake::StructureIntakeExecution;
use structure_runtime::structure_runtime::NativeCatalogInput;

use super::catalog_fixture::{policy, repository, Fixture};

impl Fixture {
    pub fn input(&mut self, name: &str) -> NativeCatalogInput {
        let path = self.root.path().join(format!("{name}.raw"));
        std::fs::copy(
            repository().join("testdata/fixtures/public-medium/iso/medium.iso"),
            &path,
        )
        .unwrap();
        let intake = StructureIntakeRef {
            case_id: self.case_id.0.clone(),
            ticket_id: uuid::Uuid::new_v4().to_string(),
            source_id: uuid::Uuid::new_v4().to_string(),
            acquisition_id: AcquisitionId(uuid::Uuid::new_v4().to_string()),
        };
        let submission = StructureSubmission {
            case_id: self.case_id.0.clone(),
            inputs: vec![StructureInputRef::Intake {
                intake: intake.clone(),
            }],
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Inventory]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: policy(),
            adapter_hints: BTreeSet::new(),
            import_options: Some(domain::structure::StructureImportOptions {
                sources: vec![domain::structure::StructureSourceImportOptions {
                    source_id: intake.source_id.clone(),
                    source_kind: DataSourceKind::Raw,
                    platform: DataSourcePlatform::Linux,
                    profile: None,
                    import_set: None,
                }],
                analysis_mode: domain::structure::StructureImportAnalysisMode::MetadataOnly,
                max_analysis_workers: None,
                max_import_workers: None,
            }),
        };
        let definition = prepare_structure_intake(PrepareStructureIntake {
            connection: &mut self.connection,
            active_case_id: &self.case_id,
            submission: &submission,
            input: &intake,
            source_kind: StructureBootstrapSourceKind::RawFile,
            source_path: &path,
        })
        .unwrap();
        let capture = match execute_structure_intake(StructureIntakeExecution {
            connection: &mut self.connection,
            case_root: self.root.path(),
            active_case_id: &self.case_id,
            definition: &definition,
            owner_id: "native-catalog-bootstrap",
            cancel: &self.cancel,
            deadline_unix_ms: None,
            validate_publication: None,
        })
        .unwrap()
        {
            StructureBootstrapResult::Observed { receipt } => receipt.capture,
            StructureBootstrapResult::Frozen { .. } => panic!("RAW input must be observed"),
            StructureBootstrapResult::Failed { failure, .. } => panic!("{failure:?}"),
        };
        let mut import_config = prepare_import_source_config_with_kind(
            path.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::Raw),
        )
        .unwrap();
        import_config.existing_data_source_id = Some(DataSourceId(intake.source_id));
        NativeCatalogInput {
            capture,
            import_config,
            job_id: self.job_id.clone(),
            max_import_workers: None,
        }
    }
}
