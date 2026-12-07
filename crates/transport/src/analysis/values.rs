use super::{model, wire};

pub(super) fn evidence_time(text: String) -> wire::EvidenceTime {
    let unix_millis = chrono::DateTime::parse_from_rfc3339(&text)
        .ok()
        .map(|value| value.timestamp_millis());
    wire::EvidenceTime { text, unix_millis }
}

pub(super) fn parse_status(value: model::AnalysisParseStatusDto) -> wire::ParseStatus {
    match value {
        model::AnalysisParseStatusDto::Parsed => wire::ParseStatus::Parsed,
        model::AnalysisParseStatusDto::Partial => wire::ParseStatus::Partial,
        model::AnalysisParseStatusDto::NotParsed => wire::ParseStatus::NotParsed,
        model::AnalysisParseStatusDto::Unavailable => wire::ParseStatus::Unavailable,
        model::AnalysisParseStatusDto::CandidateFound => wire::ParseStatus::CandidateFound,
        model::AnalysisParseStatusDto::NotFound => wire::ParseStatus::NotFound,
        model::AnalysisParseStatusDto::Failed => wire::ParseStatus::Failed,
    }
}
