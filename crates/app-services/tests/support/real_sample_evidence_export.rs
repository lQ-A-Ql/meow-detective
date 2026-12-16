use app_services::evidence::EvidenceService;
use domain::{evidence_io::FileRangeRequest, DataSourceId, FileEntryId};
use evidence_access::file_service::{CaseFileExtractionRequest, FileExtractionDestinationScope};
use persistence_source::store::{CatalogEntryType, ScanDirection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use source_kernel::active_case::ActiveCase;
use std::{path::Path, sync::Arc};

pub fn run(active: &ActiveCase, source: &DataSourceId, output: &Path) -> Value {
    eprintln!("REAL_SAMPLE_LIFECYCLE extracting");
    let record = select_file(&active.case_root, source);
    let size = record.size.unwrap();
    let connection = active.write_session().unwrap();
    let id = persistence_source::control::GlobalFileId::new(source.clone(), FileEntryId(record.id))
        .encode()
        .0;
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        &*connection,
        &active.case_root,
        &active.meta.id,
        &id,
    )
    .unwrap()
    .evidence_ref;
    let preview = Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default());
    let evidence = EvidenceService::new(
        preview.clone(),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let opened = evidence
        .open(
            &*connection,
            &active.case_root,
            &active.meta.id,
            &reference,
            None,
        )
        .unwrap();
    let bytes = evidence
        .read(
            &active.meta.id,
            &FileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset: 0,
                length: size as u32,
            },
        )
        .unwrap()
        .range
        .raw_bytes;
    assert_eq!(bytes.len() as u64, size);
    evidence
        .close(&active.meta.id, &opened.info.handle_id)
        .unwrap();
    let destination = output.join("extracted-evidence.bin");
    let result = evidence
        .extract(
            CaseFileExtractionRequest {
                case_conn: &*connection,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                file_ref: &reference,
                destination_path: &destination,
                overwrite: false,
                destination_scope: FileExtractionDestinationScope::External,
            },
            &mut |_| {},
        )
        .unwrap();
    assert!(result.size_verified);
    assert!(result.audit_persisted);
    assert_eq!(result.bytes_written, size);
    assert_eq!(std::fs::read(&destination).unwrap(), bytes);
    assert_eq!(result.sha256, hex::encode(Sha256::digest(&bytes)));
    let repeated = evidence.extract(
        CaseFileExtractionRequest {
            case_conn: &*connection,
            case_root: &active.case_root,
            case_id: &active.meta.id,
            file_ref: &reference,
            destination_path: &destination,
            overwrite: false,
            destination_scope: FileExtractionDestinationScope::External,
        },
        &mut |_| {},
    );
    assert!(repeated.is_err());
    assert_eq!(std::fs::read(&destination).unwrap(), bytes);
    preview.invalidate_case(&active.meta.id.0).unwrap();
    json!({"fileRef":reference,"bytes":size,"sha256":result.sha256,
        "destination":destination,"auditPersisted":true,"overwriteRejected":true})
}

fn select_file(root: &Path, source: &DataSourceId) -> persistence_source::store::FileEntryRecord {
    let handle = persistence_source::runtime::open_source_read_only(root, &source.0).unwrap();
    let snapshot = handle.snapshot();
    let mut cursor = None;
    loop {
        let page = handle
            .catalog_list_all(
                &snapshot,
                &source.0,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )
            .unwrap();
        if let Some(record) = page.records.into_iter().find(|record| {
            record.entry_type == CatalogEntryType::File
                && !record.deleted
                && record.encrypted == Some(false)
                && !record.name.starts_with('$')
                && record
                    .size
                    .is_some_and(|size| size > 0 && size <= 64 * 1024)
        }) {
            return record;
        }
        cursor = page.next_cursor;
        assert!(
            cursor.is_some(),
            "real source has no eligible nonempty file for extraction"
        );
    }
}
