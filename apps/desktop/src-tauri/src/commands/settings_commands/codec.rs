use app_services::cases::AppSettings;
use app_services::import::ImportAnalysisMode;
use prost::Message;
use transport::{proto::meow::application::settings::v1 as wire, rpc, CommandError};

pub(super) fn save_request(
    request: wire::SaveSettingsRequest,
) -> Result<AppSettings, CommandError> {
    let value = request
        .settings
        .ok_or_else(|| CommandError::invalid_input("settings are required"))?;
    let mode = match wire::ImportAnalysisMode::try_from(value.import_analysis_mode) {
        Ok(wire::ImportAnalysisMode::MetadataOnly) => ImportAnalysisMode::MetadataOnly,
        Ok(wire::ImportAnalysisMode::BudgetedContent) => ImportAnalysisMode::BudgetedContent,
        Ok(wire::ImportAnalysisMode::FullContent) => ImportAnalysisMode::FullContent,
        _ => {
            return Err(CommandError::invalid_input(
                "import analysis mode is invalid",
            ))
        }
    };
    Ok(AppSettings {
        case_root: value.case_root,
        image_search_paths: value.image_search_paths,
        dev_event_trace: value.dev_event_trace,
        max_import_workers: value.max_import_workers,
        max_analysis_workers: value.max_analysis_workers,
        import_analysis_mode: mode,
        hex_chunk_bytes: value.hex_chunk_bytes,
        max_viewer_range_length: value.max_viewer_range_length,
        max_inline_image_preview_bytes: value.max_inline_image_preview_bytes,
        max_inline_media_preview_bytes: value.max_inline_media_preview_bytes,
    })
}

fn settings(value: AppSettings) -> wire::AppSettings {
    wire::AppSettings {
        case_root: value.case_root,
        image_search_paths: value.image_search_paths,
        dev_event_trace: value.dev_event_trace,
        max_import_workers: value.max_import_workers,
        max_analysis_workers: value.max_analysis_workers,
        import_analysis_mode: match value.import_analysis_mode {
            ImportAnalysisMode::MetadataOnly => wire::ImportAnalysisMode::MetadataOnly as i32,
            ImportAnalysisMode::BudgetedContent => wire::ImportAnalysisMode::BudgetedContent as i32,
            ImportAnalysisMode::FullContent => wire::ImportAnalysisMode::FullContent as i32,
        },
        hex_chunk_bytes: value.hex_chunk_bytes,
        max_viewer_range_length: value.max_viewer_range_length,
        max_inline_image_preview_bytes: value.max_inline_image_preview_bytes,
        max_inline_media_preview_bytes: value.max_inline_media_preview_bytes,
    }
}

pub(super) fn get_response(result: Result<AppSettings, CommandError>) -> Vec<u8> {
    use wire::get_settings_response::Result;
    wire::GetSettingsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(settings(value)),
            Err(error) => Result::Error(rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn save_response(result: Result<AppSettings, CommandError>) -> Vec<u8> {
    use wire::save_settings_response::Result;
    wire::SaveSettingsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(settings(value)),
            Err(error) => Result::Error(rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/settings_commands.rs"]
mod tests;
