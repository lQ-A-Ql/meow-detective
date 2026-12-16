use super::run_analysis_extraction_with_reader_limits;
use domain::DataSourcePlatform;
use persistence_source::repositories::artifact_repo::ArtifactRepo;
use std::io::Read;

#[test]
fn source_analysis_compiles_links_and_dropins_and_invalidates_multi_file_checkpoints() {
    let mut source = super::source_connection();
    let evidence = source._root.path().join("systemd-inputs");
    std::fs::create_dir(&evidence).unwrap();
    let rows = [
        (
            "base",
            "[P0]/ubuntu-vg/ubuntu-lv/usr/lib/systemd/system/Worker.service",
            false,
            "[Unit]\nDescription=Worker\n[Service]\nExecStart=/worker\n[Install]\nWantedBy=multi-user.target\n",
        ),
        (
            "enable",
            "[P0]/ubuntu-vg/ubuntu-lv/etc/systemd/system/multi-user.target.wants/Worker.service",
            true,
            "/usr/lib/systemd/system/Worker.service",
        ),
        (
            "drop",
            "[P0]/ubuntu-vg/ubuntu-lv/etc/systemd/system/Worker.service.d/20-user.conf",
            false,
            "[Service]\nUser=first\n",
        ),
        (
            "blocked",
            "[P0]/ubuntu-vg/ubuntu-lv/etc/systemd/system/blocked.service",
            true,
            "/dev/null",
        ),
        (
            "blocked-vendor",
            "[P0]/ubuntu-vg/ubuntu-lv/usr/lib/systemd/system/blocked.service",
            false,
            "[Service]\nExecStart=/vendor\n",
        ),
    ];
    for (id, path, link, text) in rows {
        std::fs::write(evidence.join(id), text).unwrap();
        let mut entry = super::file_entry(id, path, text.len() as u64, false);
        entry.unix_mode = Some(if link { 0o120777 } else { 0o100644 });
        entry.hash_sha256 = Some(infrastructure::hashing::sha256_bytes(text.as_bytes()));
        super::insert_file(&source.connection, entry);
    }
    let run = |connection: &mut persistence_source::SourceWriteSession| {
        run_analysis_extraction_with_reader_limits(
            connection,
            "case-1",
            DataSourcePlatform::Linux,
            &["LinuxArtifacts"],
            |id, maximum| -> Result<Box<dyn Read>, std::io::Error> {
                let file = std::fs::File::open(evidence.join(&id.0))?;
                Ok(Box::new(file.take(maximum as u64)))
            },
        )
        .unwrap()
    };
    run(&mut source.connection);
    let records = ArtifactRepo::new(&source.connection)
        .list_by_family(Some("LinuxSystemConfig"))
        .unwrap();
    let worker = records
        .iter()
        .find(|row| {
            row.attrs.get("name").and_then(|value| value.as_str()) == Some("Worker.service")
        })
        .unwrap();
    assert_eq!(worker.attrs["state"], "enabled");
    assert_eq!(worker.attrs["user"], "first");
    assert_eq!(worker.attrs["sourceFiles"].as_array().unwrap().len(), 3);
    assert_eq!(
        records
            .iter()
            .filter(|row| row.extractor_id.as_deref() == Some("linux.systemd_unit"))
            .count(),
        2
    );
    let marker =
        persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&source.connection)
            .read("systemd.inventory:source-linux")
            .unwrap()
            .unwrap();
    assert!(
        serde_json::from_str::<serde_json::Value>(&marker).unwrap()["complete"]
            .as_bool()
            .unwrap()
    );
    let updated = b"[Service]\nUser=other\n";
    std::fs::write(evidence.join("drop"), updated).unwrap();
    let mut changed = super::file_entry("drop", rows[2].1, updated.len() as u64, false);
    changed.unix_mode = Some(0o100644);
    changed.hash_sha256 = Some(infrastructure::hashing::sha256_bytes(updated));
    super::publish_catalog_change(&source.connection, changed);
    run(&mut source.connection);
    let changed = ArtifactRepo::new(&source.connection)
        .list_by_family(Some("LinuxSystemConfig"))
        .unwrap();
    let worker = changed
        .iter()
        .find(|row| {
            row.attrs.get("name").and_then(|value| value.as_str()) == Some("Worker.service")
        })
        .unwrap();
    assert_eq!(worker.attrs["user"], "other");
}
