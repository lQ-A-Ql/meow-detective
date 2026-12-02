use std::io::BufWriter;

use artifact_storage::ObjectAddress;
use evidence_access::file_service::EnumerationStats;
use evidence_core::{FileSystemDiagnostic, FileSystemDiagnosticKind};
use serde::{ser::SerializeSeq, Deserialize, Deserializer, Serialize, Serializer};

use crate::import_pipeline::context::ImportJobContext;

use super::NativeCatalogError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogDiagnosticLocator {
    #[serde(
        serialize_with = "serialize_address",
        deserialize_with = "deserialize_address"
    )]
    pub object: ObjectAddress,
    pub bytes: u64,
    pub warnings: u64,
    pub diagnostics: u64,
}

fn deserialize_address<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ObjectAddress, D::Error> {
    let value = String::deserialize(deserializer)?;
    ObjectAddress::parse(&value).map_err(serde::de::Error::custom)
}

fn serialize_address<S: Serializer>(
    address: &ObjectAddress,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(address.as_str())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticDocument<'a> {
    version: u32,
    source_id: &'a str,
    attempt_id: &'a str,
    warnings: &'a [String],
    diagnostics: DiagnosticRecords<'a>,
}

struct DiagnosticRecords<'a>(&'a [FileSystemDiagnostic]);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticRecord<'a> {
    kind: &'a str,
    path: &'a Option<String>,
    inode: Option<u64>,
    message: &'a str,
}

impl Serialize for DiagnosticRecords<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for diagnostic in self.0 {
            let kind = match diagnostic.kind {
                FileSystemDiagnosticKind::DirectoryPartial => "directoryPartial",
                FileSystemDiagnosticKind::DirectoryUnreadable => "directoryUnreadable",
                FileSystemDiagnosticKind::EntryUnavailable => "entryUnavailable",
                FileSystemDiagnosticKind::MetadataDegraded => "metadataDegraded",
                FileSystemDiagnosticKind::TypeConflict => "typeConflict",
            };
            sequence.serialize_element(&DiagnosticRecord {
                kind,
                path: &diagnostic.path,
                inode: diagnostic.inode,
                message: &diagnostic.message,
            })?;
        }
        sequence.end()
    }
}

pub(super) fn persist(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    stats: &EnumerationStats,
) -> Result<Option<CatalogDiagnosticLocator>, NativeCatalogError> {
    if stats.warnings.is_empty() && stats.diagnostics.is_empty() {
        return Ok(None);
    }
    let workspace = crate::staging::staging_dir(ctx.case_root, &source.id.0);
    std::fs::create_dir_all(&workspace)?;
    let path = workspace.join(format!("catalog-diagnostics-{}.json", ctx.job_id.0));
    let file = std::fs::File::create(&path)?;
    let mut writer = BufWriter::new(file);
    serde_json::to_writer(
        &mut writer,
        &DiagnosticDocument {
            version: 1,
            source_id: &source.id.0,
            attempt_id: &ctx.job_id.0,
            warnings: &stats.warnings,
            diagnostics: DiagnosticRecords(&stats.diagnostics),
        },
    )
    .map_err(transport::CommandError::from_service_error)?;
    std::io::Write::flush(&mut writer)?;
    drop(writer);
    let native = source_kernel::source_db::open_fjall_source_for_build(
        ctx.source_connection()?,
        &source.id,
    )?;
    let object = native.artifacts().put_file(&path)?;
    std::fs::remove_file(path)?;
    Ok(Some(CatalogDiagnosticLocator {
        object: object.address,
        bytes: object.length,
        warnings: stats.warnings.len() as u64,
        diagnostics: stats.diagnostics.len() as u64,
    }))
}
