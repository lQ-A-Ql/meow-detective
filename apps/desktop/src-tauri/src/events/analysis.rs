use transport::{
    dto::{
        AnalysisExtractionPhaseDto, AnalysisExtractionProgressDto, AnalysisWorkProgressDto,
        AnalysisWorkStageDto, FileExtractionPhaseDto, FileExtractionProgressDto,
    },
    proto::meow::events::analysis::v1 as wire,
};

pub(super) fn extraction(
    value: &AnalysisExtractionProgressDto,
) -> wire::AnalysisExtractionProgress {
    wire::AnalysisExtractionProgress {
        run_id: value.run_id.clone(),
        case_id: value.case_id.clone(),
        data_source_id: value.data_source_id.clone(),
        category: value.category.clone(),
        label: value.label.clone(),
        phase: match value.phase {
            AnalysisExtractionPhaseDto::Discovering => wire::AnalysisExtractionPhase::Discovering,
            AnalysisExtractionPhaseDto::Preparing => wire::AnalysisExtractionPhase::Preparing,
            AnalysisExtractionPhaseDto::Extracting => wire::AnalysisExtractionPhase::Extracting,
            AnalysisExtractionPhaseDto::Persisting => wire::AnalysisExtractionPhase::Persisting,
            AnalysisExtractionPhaseDto::Completed => wire::AnalysisExtractionPhase::Completed,
            AnalysisExtractionPhaseDto::Failed => wire::AnalysisExtractionPhase::Failed,
        } as i32,
        total_candidates: value.total_candidates,
        processed_candidates: value.processed_candidates,
        structured_candidates: value.structured_candidates,
        unsupported_candidates: value.unsupported_candidates,
        text_fallback_candidates: value.text_fallback_candidates,
        warning_candidates: value.warning_candidates,
        checkpoint_hit_count: value.checkpoint_hit_count,
        artifact_count: value.artifact_count,
        timeline_event_count: value.timeline_event_count,
        current_path: value.current_path.clone(),
        detail: value.detail.clone(),
        work: value.work.as_ref().map(work),
    }
}

fn work(value: &AnalysisWorkProgressDto) -> wire::AnalysisWorkProgress {
    wire::AnalysisWorkProgress {
        stage: match value.stage {
            AnalysisWorkStageDto::Admission => wire::AnalysisWorkStage::Admission,
            AnalysisWorkStageDto::Discovery => wire::AnalysisWorkStage::Discovery,
            AnalysisWorkStageDto::CheckpointValidation => {
                wire::AnalysisWorkStage::CheckpointValidation
            }
            AnalysisWorkStageDto::RegistryPreload => wire::AnalysisWorkStage::RegistryPreload,
            AnalysisWorkStageDto::BrowserPreload => wire::AnalysisWorkStage::BrowserPreload,
            AnalysisWorkStageDto::SystemdPreload => wire::AnalysisWorkStage::SystemdPreload,
            AnalysisWorkStageDto::TimezonePreload => wire::AnalysisWorkStage::TimezonePreload,
            AnalysisWorkStageDto::GenerationVerify => wire::AnalysisWorkStage::GenerationVerify,
            AnalysisWorkStageDto::GenerationClone => wire::AnalysisWorkStage::GenerationClone,
            AnalysisWorkStageDto::ReplacementDelete => wire::AnalysisWorkStage::ReplacementDelete,
            AnalysisWorkStageDto::Processing => wire::AnalysisWorkStage::Processing,
            AnalysisWorkStageDto::CountRebuild => wire::AnalysisWorkStage::CountRebuild,
            AnalysisWorkStageDto::GenerationSeal => wire::AnalysisWorkStage::GenerationSeal,
            AnalysisWorkStageDto::Publication => wire::AnalysisWorkStage::Publication,
            AnalysisWorkStageDto::ResultBuilding => wire::AnalysisWorkStage::ResultBuilding,
            AnalysisWorkStageDto::Audit => wire::AnalysisWorkStage::Audit,
            AnalysisWorkStageDto::LocatorFlush => wire::AnalysisWorkStage::LocatorFlush,
            AnalysisWorkStageDto::Completion => wire::AnalysisWorkStage::Completion,
        } as i32,
        elapsed_ms: value.elapsed_ms,
        records: value.records,
        bytes: value.bytes,
        complete: value.complete,
    }
}

pub(super) fn file(value: &FileExtractionProgressDto) -> wire::FileExtractionProgress {
    wire::FileExtractionProgress {
        operation_id: value.operation_id.clone(),
        file_id: value.file_id.clone(),
        phase: match value.phase {
            FileExtractionPhaseDto::Preparing => wire::FileExtractionPhase::Preparing,
            FileExtractionPhaseDto::Copying => wire::FileExtractionPhase::Copying,
            FileExtractionPhaseDto::Finalizing => wire::FileExtractionPhase::Finalizing,
            FileExtractionPhaseDto::Completed => wire::FileExtractionPhase::Completed,
            FileExtractionPhaseDto::CompletedWithWarning => {
                wire::FileExtractionPhase::CompletedWithWarning
            }
            FileExtractionPhaseDto::Failed => wire::FileExtractionPhase::Failed,
        } as i32,
        bytes_written: value.bytes_written,
        total_bytes: value.total_bytes,
        percent: value.percent,
    }
}
