use domain::analysis_query::{AnalysisParseStatusDto, AndroidAnalysisRunDto};
use domain::DataSourceId;
use rusqlite::Connection;

use super::device_facts::collect_device_facts;
use super::model::AndroidFact;
use super::persistence::persist_android_analysis;
use super::source_files::SourceFiles;
use crate::analysis_service::AnalysisServiceError;
use evidence_access::file_service::SourceReadContext;

pub(crate) fn run_android_source_analysis(
    source_conn: &Connection,
    case_root: &std::path::Path,
    source_reader: &mut SourceReadContext<'_>,
    data_source_id: &DataSourceId,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<AndroidAnalysisRunDto, AnalysisServiceError> {
    let mut warnings = Vec::new();
    let mut scanned_file_count = 0u64;
    let files = SourceFiles::load(source_conn)?;
    let mut facts = collect_device_facts(
        &files,
        source_reader,
        &mut warnings,
        &mut scanned_file_count,
    )?;
    let packages = super::package_metadata::collect_packages(
        &files,
        source_reader,
        &mut warnings,
        &mut scanned_file_count,
    )?;
    sort_device_facts(&mut facts);
    persist_android_analysis(case_root, data_source_id, &facts, &packages, cancel)?;

    Ok(AndroidAnalysisRunDto {
        status: parse_status(facts.is_empty(), packages.is_empty(), &warnings),
        scanned_file_count,
        device_fact_count: facts.len() as u64,
        package_count: packages.len() as u64,
        warnings,
    })
}

fn sort_device_facts(facts: &mut [AndroidFact]) {
    facts.sort_by(|left, right| left.field.cmp(right.field));
}

fn parse_status(
    facts_empty: bool,
    packages_empty: bool,
    warnings: &[String],
) -> AnalysisParseStatusDto {
    if facts_empty && packages_empty {
        if warnings.is_empty() {
            AnalysisParseStatusDto::NotFound
        } else {
            AnalysisParseStatusDto::Partial
        }
    } else if warnings.is_empty() {
        AnalysisParseStatusDto::Parsed
    } else {
        AnalysisParseStatusDto::Partial
    }
}
