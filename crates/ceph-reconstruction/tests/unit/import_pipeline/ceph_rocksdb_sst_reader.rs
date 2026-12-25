use std::{error::Error, path::Path, sync::atomic::AtomicBool};

use ceph_wire::{BluefsExtent, BluefsFnode, CephUtime};
use domain::error::{ErrorCategory, ServiceErrorCategory};
use rocksdb_wire::{
    inspect_sst_with_visitor, KeySpaceCensusContext, RocksDbWireError, SstDataEntry,
    SstEntryVisitor, SstRangeDeletionEntry, SstVisitError, SstVisitOptions,
};

struct NoopVisitor;

impl SstEntryVisitor for NoopVisitor {
    type Error = std::convert::Infallible;

    fn visit_data(&mut self, _entry: SstDataEntry<'_>) -> Result<(), Self::Error> {
        Ok(())
    }

    fn visit_range_deletion(
        &mut self,
        _entry: SstRangeDeletionEntry<'_>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn inspect_sst(
    source: &mut BluefsSstRangeReader<'_, '_, '_>,
    file_size: u64,
    context: &KeySpaceCensusContext,
) -> Result<(), RocksDbWireError> {
    let mut visitor = NoopVisitor;
    match inspect_sst_with_visitor(
        source,
        file_size,
        SstVisitOptions::default(),
        context,
        &mut visitor,
    ) {
        Ok(_) => Ok(()),
        Err(SstVisitError::Wire(error)) => Err(error),
        Err(SstVisitError::Visitor(never)) => match never {},
    }
}

use super::{BluefsExtentReader, BluefsSstRangeReader, CephMetadataError};

fn workspace() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/ceph-metadata-errors");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn file() -> BluefsFnode {
    BluefsFnode {
        ino: 2,
        size: 256,
        mtime: CephUtime {
            seconds: 0,
            nanoseconds: 0,
        },
        extents: vec![BluefsExtent {
            bdev: 1,
            offset: 0,
            length: 256,
            struct_version: 1,
            struct_compat_version: 1,
        }],
        encoding: 0,
        content_size: 0,
        struct_version: 2,
        struct_compat_version: 1,
    }
}

#[test]
fn actual_truncated_evidence_keeps_its_io_cause_through_sst_inspection() {
    let directory = workspace();
    let path = directory.path().join("source.raw");
    std::fs::write(&path, [0u8; 256]).unwrap();
    let mut evidence = evidence_core::RawImageReader::open(&path).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(32)
        .unwrap();
    let mut extent = BluefsExtentReader::new(&mut evidence, 1, 256, 0);
    let cancel = AtomicBool::new(false);
    let mut source = BluefsSstRangeReader::new(&mut extent, &file(), &cancel).unwrap();
    let failure = inspect_sst(
        &mut source,
        256,
        &KeySpaceCensusContext::unclassified("default", "unknown").unwrap(),
    )
    .unwrap_err();
    let error = CephMetadataError::from(failure);
    assert_eq!(error.category(), ErrorCategory::Io);
    let CephMetadataError::SourceRead {
        offset,
        length,
        source,
    } = &error
    else {
        panic!("SST inspection must preserve the evidence read failure");
    };
    assert!(offset.checked_add(*length as u64).unwrap() <= 256);
    assert!(*length > 0);
    let CephMetadataError::Io(cause) = source.downcast_ref::<CephMetadataError>().unwrap() else {
        panic!("BlueFS must preserve the original I/O error");
    };
    assert_eq!(cause.kind(), std::io::ErrorKind::UnexpectedEof);
    assert!(error.source().is_some());
    assert_eq!(std::fs::metadata(path).unwrap().len(), 32);
}

#[test]
fn actual_sst_reader_reports_cancellation_before_decoding_the_evidence() {
    let directory = workspace();
    let path = directory.path().join("source.raw");
    let original = [0u8; 256];
    std::fs::write(&path, original).unwrap();
    let mut evidence = evidence_core::RawImageReader::open(&path).unwrap();
    let mut extent = BluefsExtentReader::new(&mut evidence, 1, 256, 0);
    let cancel = AtomicBool::new(true);
    let mut source = BluefsSstRangeReader::new(&mut extent, &file(), &cancel).unwrap();
    let failure = inspect_sst(
        &mut source,
        256,
        &KeySpaceCensusContext::unclassified("default", "unknown").unwrap(),
    )
    .unwrap_err();
    let error = CephMetadataError::from(failure);
    assert!(matches!(error, CephMetadataError::Cancelled));
    assert_eq!(error.category(), ErrorCategory::Cancelled);
    assert_eq!(std::fs::read(path).unwrap(), original);
}
