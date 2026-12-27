use super::*;

#[test]
fn same_size_rewrite_after_scan_cannot_bind_a_source_revision_or_publish_a_receipt() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("scan-native-identity", b"original bytes");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "scan-native-identity-owner");
    rewrite_with_preserved_mtime(&path, b"changed bytes!");
    assert_failure(
        freeze_structure_intake(
            fixture.execution(
                &definition,
                "scan-native-identity-owner",
                &AtomicBool::new(false),
            ),
            captured,
        )
        .unwrap(),
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
}

#[test]
fn completed_capture_keeps_its_history_and_rejects_reopened_native_readers_after_rewrite() {
    use evidence_access::source_runtime::load_registered_content;
    use evidence_access::source_runtime::SnapshotFactory;

    let mut fixture = Fixture::new();
    let path = fixture.raw("frozen-native-identity", b"original bytes");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let observed = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "frozen-native-identity-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    let (content, _permit) = load_registered_content(
        &fixture.connection,
        fixture.root.path(),
        &observed.capture.source,
    )
    .unwrap();
    let native =
        evidence_access::source_runtime::open_factory(&path, &DataSourceKind::Raw).unwrap();
    let factory = SnapshotFactory::wrap(native, std::sync::Arc::new(content));
    let scope = source_kernel::source_runtime::SourceReadScope::acquire_physical(
        fixture.root.path(),
        &observed.capture.source,
    )
    .unwrap()
    .with_backing_files(std::slice::from_ref(&path))
    .unwrap();
    let mut reader = factory.open_reader().unwrap();
    let mut original = [0; b"original bytes".len()];
    reader.read_exact(&mut original).unwrap();
    assert_eq!(&original, b"original bytes");
    reader.seek(SeekFrom::Start(0)).unwrap();
    #[cfg(windows)]
    {
        assert_eq!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        drop(reader);
        rewrite_with_preserved_mtime(&path, b"changed bytes!");
        assert!(scope.validate_full().is_err());
        assert!(factory.open_reader().is_err());
    }
    #[cfg(not(windows))]
    {
        rewrite_with_preserved_mtime(&path, b"changed bytes!");
        assert!(scope.validate_full().is_err());
        let mut output = [0x5a; b"original bytes".len()];
        assert!(reader.read_exact(&mut output).is_err());
        assert_eq!(output, [0; b"original bytes".len()]);
        assert!(factory.open_reader().is_err());
    }
    let mut reopened =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let (content, _permit) =
        load_registered_content(&reopened, fixture.root.path(), &observed.capture.source).unwrap();
    assert!(content.validate_snapshot(&AtomicBool::new(false)).is_err());
    assert!(
        evidence_access::source_runtime::open_factory(&path, &DataSourceKind::Raw)
            .map(|native| SnapshotFactory::wrap(native, std::sync::Arc::new(content)))
            .unwrap()
            .open_reader()
            .is_err()
    );
    assert_eq!(
        receipt(
            load_structure_intake_result(
                &mut reopened,
                fixture.root.path(),
                &fixture.case_id,
                &definition,
            )
            .unwrap()
            .unwrap(),
        ),
        observed
    );
}

fn rewrite_with_preserved_mtime(path: &Path, replacement: &[u8]) {
    let before = std::fs::metadata(path).unwrap();
    assert_eq!(before.len(), replacement.len() as u64);
    let modified = before.modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(replacement).unwrap();
    file.sync_all().unwrap();
    file.set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    let after = std::fs::metadata(path).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), modified);
}
