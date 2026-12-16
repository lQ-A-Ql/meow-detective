#[path = "../../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod runtime;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    structure::{RunOwner, RunState, StructureSubmission},
    DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::{
    import_analysis::ImportAnalysisMode, import_precheck::prepare_import_source_config_with_kind,
};
use persistence_source::analysis_results::{read_analysis_result_with_scope, AnalysisResultScope};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::JobSummaryRow;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_reconstruction::cluster_service::{
    plan_linux_evidence_set_import, LinuxEvidenceSetImportPlan,
};
use structure_runtime::{
    structure_import_service::{submit_structure_import, StructureImportRequest},
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

pub struct Fixture {
    pub runtime: runtime::Fixture,
    pub job: JobId,
    pub owner: RunOwner,
    pub submission: StructureSubmission,
    pub input_root: PathBuf,
    pub plan: Option<LinuxEvidenceSetImportPlan>,
}

impl Fixture {
    pub fn directory(include_corrupt_input: bool) -> Self {
        let runtime = runtime::Fixture::new();
        let input_root = runtime.root.path().join("logical-input");
        for directory in ["etc", "var/log"] {
            std::fs::create_dir_all(input_root.join(directory)).unwrap();
        }
        std::fs::write(
            input_root.join("etc/os-release"),
            b"NAME=\"Outcome Test Linux\"\nID=outcome-test\nVERSION_ID=\"12\"\n",
        )
        .unwrap();
        std::fs::write(input_root.join("etc/hostname"), b"outcome-host\n").unwrap();
        if include_corrupt_input {
            std::fs::write(input_root.join("var/log/wtmp"), [1u8]).unwrap();
        }
        std::fs::write(input_root.join("unindexed.bin"), [0xffu8; 64]).unwrap();
        let config = prepare_import_source_config_with_kind(
            input_root.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::LogicalDirectory),
        )
        .unwrap();
        Self::submit(
            runtime,
            input_root,
            vec![config],
            None,
            ImportAnalysisMode::FullContent,
        )
    }

    pub fn evidence_set(missing_member: bool) -> Self {
        let runtime = runtime::Fixture::new();
        let input_root = runtime.root.path().join("raw-inputs");
        std::fs::create_dir_all(&input_root).unwrap();
        let iso = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-medium/iso/medium.iso");
        std::fs::copy(&iso, input_root.join("a-readable.raw")).unwrap();
        let second = if missing_member {
            "b-unavailable.raw"
        } else {
            "b-readable.raw"
        };
        std::fs::copy(&iso, input_root.join(second)).unwrap();
        let plan = plan_linux_evidence_set_import(&input_root, None).unwrap();
        let shared = plan
            .prepare_shared_sources(&AtomicBool::new(false))
            .unwrap();
        let sources = plan.member_import_configs_from_plan(shared).unwrap();
        Self::submit(
            runtime,
            input_root,
            sources,
            Some(plan),
            ImportAnalysisMode::MetadataOnly,
        )
    }

    fn submit(
        mut runtime: runtime::Fixture,
        input_root: PathBuf,
        sources: Vec<import_core::import_precheck::ImportSourceConfig>,
        plan: Option<LinuxEvidenceSetImportPlan>,
        analysis_mode: ImportAnalysisMode,
    ) -> Self {
        let jobs = JobRepo::new(&runtime.connection);
        let job = jobs
            .create(&runtime.case_id.0, "Import data source")
            .unwrap();
        assert!(jobs.start(&job).unwrap());
        let run = submit_structure_import(StructureImportRequest {
            connection: &mut runtime.connection,
            case_root: runtime.root.path(),
            case_id: &runtime.case_id,
            job_id: &job,
            client_request_key: job.0.as_str(),
            sources,
            evidence_set: plan.as_ref(),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode,
        })
        .unwrap();
        let submission = serde_json::from_value(run.run.registration.request.payload).unwrap();
        Self {
            runtime,
            job,
            owner: run.run.registration.owner,
            submission,
            input_root,
            plan,
        }
    }

    pub fn execute(
        &mut self,
        cancelled: bool,
    ) -> Result<RunState, Box<structure_runtime::structure_run_service::StructureRunServiceError>>
    {
        execute_structure_run(StructureRunExecution {
            connection: &mut self.runtime.connection,
            case_root: self.runtime.root.path(),
            active_case_id: &self.runtime.case_id,
            owner: &self.owner,
            cancel: &Arc::new(AtomicBool::new(cancelled)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .map_err(Box::new)
    }

    pub fn job(&self) -> JobSummaryRow {
        JobRepo::new(&self.runtime.connection)
            .find_by_id(&self.job)
            .unwrap()
            .unwrap()
    }

    pub fn saved_outputs(&self) -> Vec<(String, serde_json::Value)> {
        let repository = StructureRunRepo::new(&self.runtime.connection);
        let receipts = StructureReceiptRepo::new(&self.runtime.connection);
        let mut outputs = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cursor = None;
        loop {
            let page = repository
                .list_activities(
                    &self.owner.key,
                    &self.owner.attempt_id,
                    RunPageRequest {
                        cursor,
                        ..RunPageRequest::default()
                    },
                )
                .unwrap();
            for row in page.entries {
                if !matches!(
                    row.registration.definition["work"]["adapterId"].as_str(),
                    Some("native-catalog" | "native-processing")
                ) {
                    continue;
                }
                let activity = row.registration.activity;
                let Some(receipt_id) = activity.output_receipt else {
                    continue;
                };
                let checkpoint = repository
                    .get_checkpoint(
                        &self.owner.key,
                        &self.owner.attempt_id,
                        &activity.work_key,
                        &receipt_id,
                    )
                    .unwrap()
                    .unwrap();
                let payload = checkpoint.payload;
                let kind = if payload["nativeKind"] == "catalog" {
                    "catalog"
                } else if payload["analysisProfile"] == "native-processing" {
                    "processing"
                } else {
                    continue;
                };
                if !seen.insert(checkpoint.checkpoint_id.clone()) {
                    continue;
                }
                let receipt = receipts
                    .get_for_run(&self.owner, &checkpoint.checkpoint_id)
                    .unwrap()
                    .unwrap();
                let StoredStructureReceipt::Snapshot(receipt) = receipt else {
                    panic!("native output must reference its real Snapshot receipt");
                };
                let scope: AnalysisResultScope =
                    serde_json::from_value(payload["scope"].clone()).unwrap();
                let stored = read_analysis_result_with_scope(
                    self.runtime.root.path(),
                    &receipt.source_revision,
                    &receipt.id,
                    scope,
                )
                .unwrap();
                assert_eq!(stored.receipt, receipt);
                outputs.push((kind.into(), stored.output));
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        outputs
    }
}
