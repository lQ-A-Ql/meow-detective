use domain::DataSourceKind;
use std::path::Path;

pub fn open_evidence_reader(
    source_path: &Path,
    source_kind: &DataSourceKind,
) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> {
    crate::source_runtime::open_factory(source_path, source_kind)?.open_reader()
}
