#[test]
fn diagnostics_are_streamed_into_one_content_addressed_object() {
    let root = tempfile::tempdir().unwrap();
    let objects = artifact_storage::ArtifactStore::new(root.path()).unwrap();
    let mut stats = evidence_access::file_service::EnumerationStats {
        file_count: 0,
        dir_count: 0,
        total_size: 0,
        warnings: Vec::new(),
        diagnostics: Vec::new(),
    };
    stats.warnings.push("directory metadata incomplete".into());
    stats.diagnostics.push(evidence_core::FileSystemDiagnostic {
        kind: evidence_core::FileSystemDiagnosticKind::EntryUnavailable,
        path: Some("/example".into()),
        inode: Some(42),
        message: "unavailable entry".into(),
    });
    let stored = super::write_diagnostics(&objects, "source-1", "attempt-1", &stats).unwrap();
    let bytes = objects.read(&stored.address).unwrap();
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["sourceId"], "source-1");
    assert_eq!(document["attemptId"], "attempt-1");
    assert_eq!(document["warnings"][0], stats.warnings[0]);
    assert_eq!(document["diagnostics"][0]["kind"], "entryUnavailable");
    assert_eq!(document["diagnostics"][0]["inode"], 42);
    assert_eq!(stored.length, bytes.len() as u64);
    assert_eq!(
        std::fs::read_dir(objects.objects_root().join(".staging"))
            .unwrap()
            .count(),
        0
    );
}
