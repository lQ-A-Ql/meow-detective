use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};

use artifacts_android::{inspect_apk, parse_package_restrictions, AndroidPackageRestriction};
use base64::{engine::general_purpose::STANDARD, Engine};
use domain::analysis_query::{AndroidPackageDto, AndroidPackageSummaryDto};
use domain::FileEntry;
use persistence_source::SourceReadAccess;

use super::presentation_catalog::PresentationCatalog;
use crate::analysis_service::AnalysisServiceError;
use evidence_access::file_service::{FileServiceError, RangeContentReader, SourceReadContext};

const MAX_APK_BYTES: u64 = 512 * 1024 * 1024;
const MAX_STREAMED_APK_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PACKAGE_RESTRICTIONS_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn hydrate_package_presentations(
    connection: &(impl SourceReadAccess + ?Sized),
    source_reader: &mut SourceReadContext<'_>,
    summary: &mut AndroidPackageSummaryDto,
) -> Result<(), AnalysisServiceError> {
    source_reader.validate_scope().map_err(source_read_error)?;
    let catalog = PresentationCatalog::load(connection)?;
    hydrate_package_restrictions(&catalog.restrictions, source_reader, summary)?;
    for package in &mut summary.packages {
        let Some(code_path) = package.code_path.as_deref() else {
            continue;
        };
        let Some(apk) = catalog.apk(code_path) else {
            append_package_warning(
                package,
                "APK codePath was not present in the imported file catalog".to_string(),
            );
            continue;
        };
        if apk.encrypted || apk.size.is_none_or(|size| size > MAX_APK_BYTES) {
            continue;
        }
        match source_reader.open_file_range_by_id(&apk.id) {
            Ok(RangeContentReader::Seekable(reader)) => {
                apply_apk_presentation(package, inspect_apk(reader));
            }
            Ok(RangeContentReader::Streaming(mut reader)) => {
                if apk.size.is_none_or(|size| size > MAX_STREAMED_APK_BYTES) {
                    continue;
                }
                let mut bytes = Vec::new();
                reader
                    .read_to_end(&mut bytes)
                    .map_err(|error| source_read_error(FileServiceError::Io(error)))?;
                apply_apk_presentation(package, inspect_apk(Cursor::new(bytes)));
            }
            Err(error) => {
                append_package_warning(package, partial_read_warning(source_reader, error)?)
            }
        }
    }
    let mut warnings = std::mem::take(&mut summary.warnings)
        .into_iter()
        .collect::<BTreeSet<_>>();
    warnings.extend(
        summary
            .packages
            .iter()
            .filter_map(|package| package.warning.clone()),
    );
    summary.warnings = warnings.into_iter().collect();
    source_reader.validate_scope().map_err(source_read_error)?;
    Ok(())
}

fn hydrate_package_restrictions(
    entries: &[FileEntry],
    source_reader: &mut SourceReadContext<'_>,
    summary: &mut AndroidPackageSummaryDto,
) -> Result<(), AnalysisServiceError> {
    let mut restrictions = BTreeMap::new();
    for entry in entries {
        if entry.encrypted
            || entry
                .size
                .is_none_or(|size| size > MAX_PACKAGE_RESTRICTIONS_BYTES as u64)
        {
            summary.warnings.push(format!(
                "{}: package restrictions are encrypted or exceed the read budget",
                entry.path
            ));
            continue;
        }
        let bytes =
            match source_reader.read_file_header_by_id(&entry.id, MAX_PACKAGE_RESTRICTIONS_BYTES) {
                Ok(bytes) => bytes,
                Err(error) => {
                    summary.warnings.push(format!(
                        "{}: {}",
                        entry.path,
                        partial_read_warning(source_reader, error)?
                    ));
                    continue;
                }
            };
        let parsed = match parse_package_restrictions(&bytes) {
            Ok(parsed) => parsed,
            Err(error) => {
                summary.warnings.push(format!("{}: {error}", entry.path));
                continue;
            }
        };
        let Some(user_id) = user_id_from_path(&entry.path) else {
            summary.warnings.push(format!(
                "{}: Android user identifier is invalid",
                entry.path
            ));
            continue;
        };
        for restriction in parsed {
            insert_restriction(&mut restrictions, user_id, restriction);
        }
    }
    for package in &mut summary.packages {
        let Some((user_id, restriction)) = restrictions.get(&package.package_name) else {
            continue;
        };
        package.user_id = Some(*user_id);
        package.user_state = restriction_state(restriction).map(str::to_string);
    }
    Ok(())
}

fn partial_read_warning(
    reader: &mut SourceReadContext<'_>,
    error: FileServiceError,
) -> Result<String, AnalysisServiceError> {
    reader.validate_scope().map_err(source_read_error)?;
    match error {
        FileServiceError::Cancelled
        | FileServiceError::Db(_)
        | FileServiceError::Security(_)
        | FileServiceError::PathTraversal(_) => Err(source_read_error(error)),
        FileServiceError::Io(ref error) if error.kind() == std::io::ErrorKind::Interrupted => {
            Err(AnalysisServiceError::Cancelled)
        }
        error => Ok(error.to_string()),
    }
}

fn source_read_error(error: FileServiceError) -> AnalysisServiceError {
    match error {
        FileServiceError::Cancelled => AnalysisServiceError::Cancelled,
        FileServiceError::Db(persistence_sqlite::DbError::ReadCancelled) => {
            AnalysisServiceError::Cancelled
        }
        FileServiceError::Db(error) => AnalysisServiceError::Db(error),
        FileServiceError::Io(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            AnalysisServiceError::Cancelled
        }
        FileServiceError::Io(error) => AnalysisServiceError::Io(error),
        error => AnalysisServiceError::Read(error.to_string()),
    }
}

fn insert_restriction(
    restrictions: &mut BTreeMap<String, (u32, AndroidPackageRestriction)>,
    user_id: u32,
    restriction: AndroidPackageRestriction,
) {
    match restrictions.get(&restriction.package_name) {
        Some((existing_user, _)) if *existing_user <= user_id => {}
        _ => {
            restrictions.insert(restriction.package_name.clone(), (user_id, restriction));
        }
    }
}

fn user_id_from_path(path: &str) -> Option<u32> {
    let components = path.replace('\\', "/");
    let mut components = components.split('/');
    while let Some(component) = components.next() {
        if component == "users" {
            return components.next().and_then(|value| value.parse().ok());
        }
    }
    None
}

fn restriction_state(restriction: &AndroidPackageRestriction) -> Option<&'static str> {
    if restriction.installed == Some(false) {
        return Some("notInstalled");
    }
    if restriction.suspended == Some(true) {
        return Some("suspended");
    }
    if restriction.hidden == Some(true) {
        return Some("hidden");
    }
    if restriction.enabled_state.is_some_and(|value| value >= 2) {
        return Some("disabled");
    }
    if restriction.stopped == Some(true) {
        return Some("stopped");
    }
    (restriction.installed == Some(true)).then_some("installed")
}

fn apply_apk_presentation(
    package: &mut AndroidPackageDto,
    presentation: Result<
        artifacts_android::AndroidApkPresentation,
        artifacts_android::ApkInspectError,
    >,
) {
    match presentation {
        Ok(presentation) => {
            package.app_name = presentation.app_name;
            package.icon_data_url = presentation.icon.map(|icon| {
                format!(
                    "data:{};base64,{}",
                    icon.mime_type,
                    STANDARD.encode(icon.bytes)
                )
            });
        }
        Err(error) => append_package_warning(package, error.to_string()),
    }
}

fn append_package_warning(package: &mut AndroidPackageDto, warning: String) {
    package.warning = match package.warning.take() {
        Some(existing) => Some(format!("{existing}; {warning}")),
        None => Some(warning),
    };
}

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/android/presentation.rs"]
mod tests;
