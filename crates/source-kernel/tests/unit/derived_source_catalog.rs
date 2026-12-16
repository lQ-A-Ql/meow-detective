use super::*;
use persistence_source::SourceWriteSession;

#[test]
fn loads_only_current_catalog_identity() {
    let root = tempfile::tempdir().expect("create source workspace");
    let connection = SourceWriteSession::open_or_create(
        root.path(),
        &domain::DataSourceId("catalog-identity".into()),
    )
    .expect("open database");
    let fingerprint = catalog_fingerprint("lineage-1");
    let manifest = serde_json::json!({
        "materializerVersion": CATALOG_MATERIALIZER_VERSION,
        "inputFingerprint": fingerprint,
    });
    SourceMetaRepo::new(&connection)
        .write(SOURCE_META_KEY, &manifest.to_string())
        .expect("insert manifest");

    assert_eq!(
        load_catalog_fingerprint(&connection).expect("load identity"),
        Some(fingerprint)
    );

    SourceMetaRepo::new(&connection)
        .write(
            SOURCE_META_KEY,
            &serde_json::json!({
                "materializerVersion": CATALOG_MATERIALIZER_VERSION + 1,
                "inputFingerprint": "stale",
            })
            .to_string(),
        )
        .expect("make manifest stale");
    assert_eq!(
        load_catalog_fingerprint(&connection).expect("load stale identity"),
        None
    );
}
