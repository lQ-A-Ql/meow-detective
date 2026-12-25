//! Opt-in USB parser -> artifact persistence -> USB-tab summary regression.
use analysis_core::analysis_service::{self, EvidenceCandidate};
use evidence_core::FileSystemReader;
use image_e01::E01Reader;
use persistence_source::repositories::ArtifactRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use std::{io::Read, path::PathBuf};

#[test]
#[ignore = "requires FORENSICS_USB_E01_FIXTURE private Windows E01 with USB storage history"]
fn usb_storage_history_survives_extraction_and_summary() {
    let image =
        PathBuf::from(std::env::var_os("FORENSICS_USB_E01_FIXTURE").expect("explicit fixture"));
    let before = std::fs::metadata(&image).unwrap();
    let mut reader = E01Reader::open(&image).unwrap();
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader).unwrap();
    let fs = probe
        .candidates
        .iter()
        .filter(|c| {
            matches!(
                c.kind,
                evidence_access::datasource_service::ImageFilesystemKind::Ntfs
            )
        })
        .find_map(|candidate| {
            let fs = fs_ntfs::NtfsReader::open(
                Box::new(E01Reader::open(&image).unwrap()),
                candidate.offset,
            )
            .ok()?;
            fs.open_file("Windows/System32/config/SYSTEM").ok()?;
            Some(fs)
        })
        .expect("Windows SYSTEM filesystem");
    let mut bytes = Vec::new();
    fs.open_file("Windows/System32/config/SYSTEM")
        .unwrap()
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() <= 128 * 1024 * 1024);

    let candidate = EvidenceCandidate {
        file_id: domain::FileEntryId("usb-system".into()),
        data_source_id: "usb-source".into(),
        partition_index: None,
        path: "Windows/System32/config/SYSTEM".into(),
        size: bytes.len() as u64,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "usb-system".into(),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "registry_hive".into(),
        parser: "registry.hive".into(),
        category: "Registry".into(),
    };
    let mut outcome =
        analysis_service::extract_registry_candidate(&candidate, &bytes, None, None, None);
    let software_candidate = EvidenceCandidate {
        file_id: domain::FileEntryId("usb-software".into()),
        data_source_id: "usb-source".into(),
        partition_index: candidate.partition_index,
        path: "Windows/System32/config/SOFTWARE".into(),
        size: 0,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "usb-software".into(),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "registry_hive".into(),
        parser: "registry.hive".into(),
        category: "Registry".into(),
    };
    let mut software_bytes = Vec::new();
    fs.open_file("Windows/System32/config/SOFTWARE")
        .unwrap()
        .take(256 * 1024 * 1024)
        .read_to_end(&mut software_bytes)
        .unwrap();
    if !software_bytes.is_empty() {
        outcome.artifacts.extend(
            analysis_service::extract_registry_candidate(
                &software_candidate,
                &software_bytes,
                None,
                None,
                None,
            )
            .artifacts,
        );
    }
    let artifacts: Vec<_> = outcome
        .artifacts
        .into_iter()
        .filter(|a| {
            matches!(
                a.family.as_str(),
                "RegistryUsbDevice" | "RegistryPortableDevice"
            )
        })
        .collect();
    assert!(!artifacts.is_empty(), "USB storage history must be found");
    let temp = tempfile::TempDir::new().unwrap();
    let case =
        app_services::cases::create_case(&temp.path().join("cases"), "usb-history", None).unwrap();
    case.with_write(|conn| -> persistence_sqlite::DbResult<_> {
        DataSourceRepo::new(conn).insert_with_storage(
            &case.meta.id,
            &domain::DataSource {
                id: domain::DataSourceId("usb-source".into()),
                name: "USB fixture".into(),
                kind: domain::DataSourceKind::E01,
                source_path: image.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            },
            &persistence_source::control::source_storage(
                &(domain::DataSourceId("usb-source".into())).0,
                None,
                None,
            ),
        )?;
        let source_control = persistence_source::SourceWriteSession::open_or_create(
            &case.case_root,
            &domain::DataSourceId("usb-source".into()),
        )?;
        ArtifactRepo::new(&source_control).insert_batch(
            &artifacts,
            &case.meta.id.0,
            "usb-source",
        )?;
        let summary = analysis_service::get_registry_structured_summary(&source_control).unwrap();
        assert_eq!(summary.usb_devices.len(), 1);
        assert_eq!(summary.usb_devices[0].drive_letter.as_deref(), Some("D:"));
        assert_eq!(
            summary.usb_devices[0].volume_label.as_deref(),
            Some("Samsung_T5")
        );
        assert_eq!(
            summary.usb_devices[0].device_name,
            "Samsung Portable SSD T5 SCSI Disk Device"
        );
        eprintln!(
            "USB summary: {}",
            serde_json::to_string_pretty(&summary.usb_devices).unwrap()
        );
        Ok(())
    })
    .unwrap();
    let after = std::fs::metadata(&image).unwrap();
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
}
