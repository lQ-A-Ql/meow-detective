use std::sync::Mutex;

use domain::analysis_query::{AnalysisExtractionPhaseDto, AnalysisExtractionProgressDto};
use domain::DataSourcePlatform;
use import_core::native_processing_service::{
    execute_native_processing, NativeProcessingKind, NativeProcessingProgress,
};
use persistence_source::repositories::timeline_repo::TimelineRepo;
use transport::dto::TaskProgressWorkDto;

use super::fixture::Fixture;

#[derive(Default)]
struct RecordedProgress {
    analysis: Mutex<Vec<AnalysisExtractionProgressDto>>,
    timeline: Mutex<Vec<TimelineUpdate>>,
}

struct TimelineUpdate {
    case_id: String,
    source_id: String,
    work: TaskProgressWorkDto,
    done: u64,
    total: Option<u64>,
}

impl NativeProcessingProgress for RecordedProgress {
    fn run_changed(&self, _: &domain::structure_query::RunSignal) {}

    fn analysis(&self, progress: AnalysisExtractionProgressDto) {
        self.analysis.lock().unwrap().push(progress);
    }

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        work: TaskProgressWorkDto,
        done: u64,
        total: Option<u64>,
    ) {
        self.timeline.lock().unwrap().push(TimelineUpdate {
            case_id: case_id.into(),
            source_id: source_id.into(),
            work,
            done,
            total,
        });
    }
}

#[test]
fn actual_extraction_callbacks_preserve_source_and_parser_counts() {
    let mut fixture = Fixture::new();
    fixture.write("home/investigator/.bash_history", b"pwd\nls -la\n");
    fixture.import(DataSourcePlatform::Linux);
    let progress = RecordedProgress::default();
    let mut request = fixture.request(NativeProcessingKind::Artifacts);
    request.run_id = "native-progress-artifacts";
    request.progress = Some(&progress);
    let result = execute_native_processing(request).unwrap();
    assert!(result.is_complete());
    let updates = progress.analysis.lock().unwrap();
    assert!(!updates.is_empty());
    assert!(updates.iter().all(|update| {
        update.run_id == "native-progress-artifacts"
            && update.case_id == fixture.case_id.0
            && update.data_source_id == fixture.source().id.0
    }));
    assert!(updates.iter().any(|update| {
        update.category == "LinuxCommands"
            && update.phase == AnalysisExtractionPhaseDto::Completed
            && update.artifact_count == 2
    }));
    let native = fixture.source_connection();
    let summary =
        analysis_core::analysis_service::get_linux_artifact_summary(&native, 0, 20).unwrap();
    assert_eq!(summary.bash_command_count, 2);
    assert_eq!(summary.bash_commands.len(), 2);
    fixture.assert_no_phase_records();
}

#[test]
fn actual_timeline_callbacks_report_native_identity_events_and_graph_work() {
    let mut fixture = Fixture::new();
    fixture.write("report.txt", b"actual timeline progress\n");
    fixture.import(DataSourcePlatform::Linux);
    let progress = RecordedProgress::default();
    let mut request = fixture.request(NativeProcessingKind::Timeline);
    request.progress = Some(&progress);
    let result = execute_native_processing(request).unwrap();
    assert!(result.is_complete());
    assert!(result.counts.timeline_records > 0);
    let updates = progress.timeline.lock().unwrap();
    assert!(updates.iter().all(|update| {
        update.case_id == fixture.case_id.0 && update.source_id == fixture.source().id.0
    }));
    for work in [
        TaskProgressWorkDto::TimelineIdentity,
        TaskProgressWorkDto::TimelineWorkspace,
        TaskProgressWorkDto::TimelineEvents,
        TaskProgressWorkDto::TimelineGraphPrepare,
        TaskProgressWorkDto::TimelineGraph,
    ] {
        assert!(updates.iter().any(|update| update.work == work), "{work:?}");
    }
    assert!(updates.iter().any(|update| {
        update.work == TaskProgressWorkDto::TimelineIdentity
            && update.done > 0
            && update.total == Some(update.done)
    }));
    let source = fixture.source_connection();
    assert_eq!(
        TimelineRepo::new(&source).count().unwrap(),
        result.counts.timeline_records
    );
    fixture.assert_no_phase_records();
}
