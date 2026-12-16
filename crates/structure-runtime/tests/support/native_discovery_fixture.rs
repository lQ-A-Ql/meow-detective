use super::runtime_api as structure_runtime;
use std::{
    collections::BTreeSet,
    fs::File,
    path::{Path, PathBuf},
};

use domain::structure::{
    AcquisitionId, SourceCaptureRef, StructureBootstrapResult, StructureBootstrapSourceKind,
    StructureInputRef, StructureIntakeRef, StructureSubmission,
};
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::intake::StructureIntakeExecution;

use super::catalog_fixture::Fixture;

pub fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn image(fixture: &Fixture, relative: &str, name: &str) -> PathBuf {
    let target = fixture.root.path().join(name);
    std::io::copy(
        &mut flate2::read::GzDecoder::new(
            File::open(
                repository()
                    .join("testdata/fixtures/public-small")
                    .join(relative),
            )
            .unwrap(),
        ),
        &mut File::create(&target).unwrap(),
    )
    .unwrap();
    target
}

pub fn freeze(
    fixture: &mut Fixture,
    path: &Path,
    kind: StructureBootstrapSourceKind,
) -> SourceCaptureRef {
    let input = StructureIntakeRef {
        case_id: fixture.case_id.0.clone(),
        ticket_id: uuid::Uuid::new_v4().to_string(),
        source_id: uuid::Uuid::new_v4().to_string(),
        acquisition_id: AcquisitionId(uuid::Uuid::new_v4().to_string()),
    };
    let submission = StructureSubmission {
        case_id: fixture.case_id.0.clone(),
        inputs: vec![StructureInputRef::Intake {
            intake: input.clone(),
        }],
        targets: vec![],
        version_selection: domain::structure::VersionSelection::Current,
        goals: BTreeSet::from([domain::structure::StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: super::catalog_fixture::policy(),
        adapter_hints: BTreeSet::new(),
        import_options: None,
    };
    let definition = prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &input,
        source_kind: kind,
        source_path: path,
    })
    .unwrap();
    let result = execute_structure_intake(StructureIntakeExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        definition: &definition,
        owner_id: "native-discovery-input",
        cancel: &fixture.cancel,
        deadline_unix_ms: None,
        validate_publication: None,
    })
    .unwrap();
    match result {
        StructureBootstrapResult::Frozen { receipt } => receipt.capture,
        StructureBootstrapResult::Observed { receipt } => receipt.capture,
        StructureBootstrapResult::Failed { failure, .. } => panic!("{failure:?}"),
    }
}

pub fn images(
    fixture: &mut Fixture,
    profile: &str,
    prefix: &str,
    count: usize,
) -> Vec<SourceCaptureRef> {
    (0..count)
        .map(|index| {
            let path = image(
                fixture,
                &format!("{profile}/{prefix}-{index}.raw.gz"),
                &format!("input-{index}.raw"),
            );
            freeze(fixture, &path, StructureBootstrapSourceKind::RawFile)
        })
        .collect()
}
