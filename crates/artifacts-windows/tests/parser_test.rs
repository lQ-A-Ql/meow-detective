#[cfg(windows)]
#[path = "support/compressed_prefetch.rs"]
mod compressed_prefetch;
#[cfg(windows)]
use compressed_prefetch::build_prefetch_mam_v30;
#[path = "support/parser_fixtures.rs"]
mod parser_fixtures;

use artifacts_core::{ArtifactContext, ArtifactExtractor, ExtractorRegistry, VecSink};
use artifacts_windows::{
    extract_boot_shutdown_events, extract_boot_shutdown_events_from_json_records,
    JumpListExtractor, LnkExtractor, PrefetchExtractor, RecycleBinExtractor, SruExtractor,
    ThumbcacheExtractor,
};
use chrono::{TimeZone, Utc};
use domain::FileEntryId;
use serde_json::json;
use testing::builders::{build_lnk, build_prefetch_v30, build_recycle_bin_i};

fn t(s: &str) -> FileEntryId {
    FileEntryId(s.to_string())
}

// --- Robustness tests ---

#[test]
fn prefetch_truncated_no_panic() {
    let extractor = PrefetchExtractor;
    let ctx = ArtifactContext {
        file_id: t("trunc"),
        file_path: "bad.pf".into(),
        reader: Box::new(std::io::Cursor::new(vec![0xAB, 0xCD])),
    };
    let mut sink = VecSink::new();
    let _ = extractor.run(ctx, &mut sink);
}

#[test]
fn lnk_truncated_no_panic() {
    let extractor = LnkExtractor;
    let ctx = ArtifactContext {
        file_id: t("trunc"),
        file_path: "bad.lnk".into(),
        reader: Box::new(std::io::Cursor::new(vec![0u8; 10])),
    };
    let mut sink = VecSink::new();
    let _ = extractor.run(ctx, &mut sink);
}

// --- Format-correct fixture tests ---

#[test]
fn prefetch_fixture_extracts_exe_and_runs() {
    let t1 = Utc.with_ymd_and_hms(2024, 1, 15, 12, 0, 0).unwrap();
    let t2 = Utc.with_ymd_and_hms(2024, 1, 16, 8, 30, 0).unwrap();
    let data = build_prefetch_v30("CMD.EXE", 5, &[t1, t2]);

    let extractor = PrefetchExtractor;
    assert!(extractor.supports_path("CMD.EXE-DEADBEEF.pf"));
    let ctx = ArtifactContext {
        file_id: t("pf-001"),
        file_path: "CMD.EXE-DEADBEEF.pf".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();
    assert!(report.artifacts_found > 0);
    assert!(!sink.timeline_events.is_empty(), "Expected timeline events");
    assert_eq!(sink.artifacts[0].family, "Prefetch");
    assert!(sink.artifacts[0].title.contains("CMD.EXE"));
}

#[test]
fn mam_prefetch_fails_closed_without_decompression() {
    let mut data = build_prefetch_v30("CMD.EXE", 5, &[]);
    data[0..4].copy_from_slice(b"MAM\x04");
    data[4..8].copy_from_slice(&(4096u32).to_le_bytes());

    let extractor = PrefetchExtractor;
    let ctx = ArtifactContext {
        file_id: t("pf-mam"),
        file_path: "CMD.EXE-DEADBEEF.pf".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();

    assert_eq!(report.artifacts_found, 0);
    assert_eq!(report.timeline_events, 0);
    assert_eq!(report.errors.len(), 1);
    assert!(sink.artifacts.is_empty());
}

#[cfg(windows)]
#[test]
fn mam_prefetch_fixture_extracts_exe_and_runs() {
    let t1 = Utc.with_ymd_and_hms(2024, 1, 15, 12, 0, 0).unwrap();
    let t2 = Utc.with_ymd_and_hms(2024, 1, 16, 8, 30, 0).unwrap();
    let data = build_prefetch_mam_v30("CMD.EXE", 5, &[t1, t2]);

    let extractor = PrefetchExtractor;
    let ctx = ArtifactContext {
        file_id: t("pf-mam-real"),
        file_path: "CMD.EXE-DEADBEEF.pf".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();

    assert_eq!(report.artifacts_found, 1);
    assert_eq!(sink.artifacts[0].family, "Prefetch");
    assert!(sink.artifacts[0].title.contains("CMD.EXE"));
    assert_eq!(
        sink.artifacts[0]
            .attrs
            .get("run_count")
            .and_then(|value| value.as_u64()),
        Some(5)
    );
    assert_eq!(report.timeline_events, 2);
}

#[test]
fn prefetch_utf16_name_uses_aligned_nul_terminator() {
    let data = build_prefetch_v30("CMD.EXE", 5, &[]);

    let extractor = PrefetchExtractor;
    let ctx = ArtifactContext {
        file_id: t("pf-utf16"),
        file_path: "CMD.EXE-DEADBEEF.pf".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();

    assert_eq!(report.artifacts_found, 1);
    assert!(sink.artifacts[0].title.contains("CMD.EXE"));
}

#[test]
fn lnk_fixture_extracts_target_path() {
    let ct = Utc.with_ymd_and_hms(2024, 1, 15, 12, 0, 0).unwrap();
    let wt = Utc.with_ymd_and_hms(2024, 1, 16, 8, 0, 0).unwrap();
    let data = build_lnk(
        Some("C:\\Windows\\System32\\cmd.exe"),
        Some(ct),
        Some(wt),
        1024,
    );

    let extractor = LnkExtractor;
    assert!(extractor.supports_path("shortcut.lnk"));
    let ctx = ArtifactContext {
        file_id: t("lnk-001"),
        file_path: "shortcut.lnk".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();
    assert!(report.artifacts_found > 0);
    let attrs = &sink.artifacts[0].attrs;
    let tp = attrs
        .get("target_path")
        .map(|v| v.as_str().unwrap_or(""))
        .unwrap_or("");
    assert!(
        tp.contains("cmd.exe"),
        "Expected cmd.exe in target_path, got: '{}', attrs: {:?}",
        tp,
        attrs
    );
}

#[test]
fn recycle_bin_fixture_extracts_path_and_time() {
    let dt = Utc.with_ymd_and_hms(2024, 6, 15, 10, 30, 0).unwrap();
    let data = build_recycle_bin_i("C:\\Users\\alice\\Documents\\secret.docx", 65536, dt);

    let extractor = RecycleBinExtractor;
    assert!(extractor.supports_path("$Recycle.Bin/$IA1B2C3D4E5.exe"));
    let ctx = ArtifactContext {
        file_id: t("rb-001"),
        file_path: "$Recycle.Bin/$IA1B2C3D4E5.exe".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();
    assert!(report.artifacts_found > 0);
    let attrs = &sink.artifacts[0].attrs;
    assert!(
        attrs.contains_key("original_path"),
        "Expected original_path in attrs"
    );
    assert!(
        attrs
            .get("original_path")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("secret"),
        "Expected path to contain 'secret'"
    );
    assert!(
        !sink.timeline_events.is_empty(),
        "Expected FILE_DELETED event"
    );
}

#[test]
fn evtx_json_records_extract_boot_shutdown_candidates() {
    let extraction = extract_boot_shutdown_events_from_json_records(
        &[
            json!({
                "Event": {
                    "System": {
                        "Provider": { "@Name": "EventLog" },
                        "Channel": "System",
                        "EventID": 6005,
                        "EventRecordID": 10,
                        "TimeCreated": { "@SystemTime": "2026-02-01T00:00:00Z" }
                    }
                }
            }),
            json!({
                "Event": {
                    "System": {
                        "Provider": "EventLog",
                        "Channel": "System",
                        "EventID": { "#text": "6008" },
                        "EventRecordID": "11",
                        "TimeCreated": "2026-02-01 01:30:00 +0000"
                    }
                }
            }),
            json!({
                "Event": {
                    "System": {
                        "Provider": { "Name": "User32" },
                        "Channel": "System",
                        "EventID": "1074",
                        "EventRecordID": 12,
                        "TimeCreated": { "SystemTime": "2026-02-01T02:00:00Z" }
                    }
                }
            }),
            json!({"Event":{"System":{"EventID":7045}}}),
        ],
        "Windows/System32/winevt/Logs/System.evtx",
    )
    .expect("json extraction should succeed");

    assert!(extraction.warnings.is_empty());
    assert_eq!(extraction.events.len(), 3);
    assert_eq!(extraction.events[0].event_id, 6005);
    assert_eq!(extraction.events[0].kind.as_str(), "eventLogStarted");
    assert_eq!(extraction.events[0].timestamp, "2026-02-01T00:00:00+00:00");
    assert_eq!(extraction.events[0].record_id, Some(10));
    assert_eq!(extraction.events[0].provider.as_deref(), Some("EventLog"));
    assert_eq!(extraction.events[1].event_id, 6008);
    assert_eq!(extraction.events[1].kind.as_str(), "unexpectedShutdown");
    assert_eq!(extraction.events[1].record_id, Some(11));
    assert!(extraction.events[1]
        .note
        .contains("unexpected prior shutdown"));
    assert_eq!(extraction.events[2].event_id, 1074);
    assert_eq!(extraction.events[2].kind.as_str(), "plannedShutdown");
    assert_eq!(extraction.events[2].provider.as_deref(), Some("User32"));
}

#[test]
fn evtx_json_records_use_provider_and_channel_at_arbitrary_log_paths() {
    let result = extract_boot_shutdown_events_from_json_records(
        &[json!({
            "Event": {
                "System": {
                    "Provider": { "@Name": "EventLog" },
                    "Channel": "System",
                    "EventID": 6005,
                    "TimeCreated": { "@SystemTime": "2026-02-01T00:00:00Z" }
                }
            }
        })],
        "Windows/Temp/UnknownChannel.evtx",
    );

    let extraction = result.unwrap();
    assert_eq!(extraction.events.len(), 1);
    assert_eq!(extraction.events[0].event_id, 6005);
    assert_eq!(
        extraction.events[0].source_path,
        "Windows/Temp/UnknownChannel.evtx"
    );
}

#[test]
fn evtx_binary_parser_rejects_truncated_content_at_arbitrary_log_paths() {
    let result = extract_boot_shutdown_events(b"ElfFile\0", "Windows/Temp/UnknownChannel.evtx");

    assert!(matches!(
        result,
        Err(artifacts_windows::evtx::EvtxBootError::ParserInit { .. })
    ));
}

#[test]
fn jumplist_invalid_container_is_rejected() {
    let extractor = JumpListExtractor;
    assert!(extractor.supports_path(
        "C:/Users/alice/AppData/Roaming/Microsoft/Windows/Recent/AutomaticDestinations/5f7b5f7e3243a7b8.automaticDestinations-ms"
    ));
    assert!(extractor.supports_path(
        "C:/Users/alice/AppData/Roaming/Microsoft/Windows/Recent/CustomDestinations/example.customDestinations-ms"
    ));
    assert!(!extractor.supports_path("C:/Users/alice/Documents/message.msg"));
    assert!(!extractor.supports_path("C:/Users/alice/Documents/shortcut.lnk"));

    let data = b"valid-looking AutomaticDestinations data without embedded shell links".to_vec();
    let ctx = ArtifactContext {
        file_id: t("jl-001"),
        file_path: "5f7b5f7e3243a7b8.automaticDestinations-ms".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    assert!(extractor.run(ctx, &mut sink).is_err());
    assert!(sink.timeline_events.is_empty());
    assert!(sink.artifacts.is_empty());
}

#[test]
fn thumbcache_minimal_header_extracts_metadata_artifact() {
    let extractor = ThumbcacheExtractor;
    assert!(extractor
        .supports_path("C:/Users/alice/AppData/Local/Microsoft/Windows/Explorer/thumbcache_32.db"));
    assert!(extractor.supports_path(
        "C:/Users/alice/AppData/Local/Microsoft/Windows/Explorer/thumbcache_256.db"
    ));
    assert!(!extractor
        .supports_path("C:/Users/alice/AppData/Local/Microsoft/Windows/Explorer/iconcache_32.db"));

    let mut data = vec![0u8; 24];
    data[0..4].copy_from_slice(b"CMMM");
    data[4..8].copy_from_slice(&21u32.to_le_bytes());
    data[8..12].copy_from_slice(&2u32.to_le_bytes());
    data[16..20].copy_from_slice(&24u32.to_le_bytes());

    let ctx = ArtifactContext {
        file_id: t("tc-001"),
        file_path: "thumbcache_256.db".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();

    assert_eq!(report.artifacts_found, 1);
    assert!(report.errors.is_empty());
    assert_eq!(sink.artifacts.len(), 1);
    assert_eq!(sink.artifacts[0].family, "Thumbcache");
    let attrs = &sink.artifacts[0].attrs;
    assert_eq!(attrs.get("file_size").and_then(|v| v.as_u64()), Some(24));
    assert_eq!(attrs.get("version").and_then(|v| v.as_u64()), Some(21));
    assert_eq!(attrs.get("cache_type").and_then(|v| v.as_u64()), Some(2));
    assert_eq!(
        attrs.get("cache_type_desc").and_then(|v| v.as_str()),
        Some("256")
    );
}

#[test]
fn sru_invalid_minimal_content_is_rejected() {
    let extractor = SruExtractor;
    assert!(extractor.supports_path("C:/Windows/System32/sru/SRUDB.DAT"));
    assert!(extractor.supports_path("C:\\Windows\\System32\\sru\\SRUDB.DAT"));
    assert!(!extractor.supports_path("C:/Windows/System32/config/SYSTEM"));

    let ctx = ArtifactContext {
        file_id: t("sru-001"),
        file_path: "C:/Windows/System32/sru/SRUDB.DAT".into(),
        reader: Box::new(std::io::Cursor::new(b"not sqlite".to_vec())),
    };
    let mut sink = VecSink::new();
    assert!(extractor.run(ctx, &mut sink).is_err());
    assert!(sink.artifacts.is_empty());
    assert!(sink.timeline_events.is_empty());
}

#[test]
fn sru_sqlite_header_reports_format_mismatch_without_artifacts() {
    let extractor = SruExtractor;
    let mut data = vec![0u8; 1024];
    data[0..16].copy_from_slice(b"SQLite format 3\0");

    let ctx = ArtifactContext {
        file_id: t("sru-sqlite"),
        file_path: "C:/Windows/System32/sru/SRUDB.DAT".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    assert!(extractor.run(ctx, &mut sink).is_err());
    assert!(sink.artifacts.is_empty());
}

#[test]
fn sru_ese_header_reports_file_level_artifact() {
    let extractor = SruExtractor;
    let data = parser_fixtures::bytes("SRUDB.dat.gz");

    let ctx = ArtifactContext {
        file_id: t("sru-ese"),
        file_path: "C:/Windows/System32/sru/SRUDB.DAT".into(),
        reader: Box::new(std::io::Cursor::new(data)),
    };
    let mut sink = VecSink::new();
    let report = extractor.run(ctx, &mut sink).unwrap();

    assert_eq!(report.artifacts_found, 1);
    assert_eq!(sink.artifacts.len(), 1);
    assert_eq!(sink.artifacts[0].family, "SRU");
    assert_eq!(sink.artifacts[0].attrs["metadata_only"], true);
}

#[test]
fn lnk_public_xp_fixture_preserves_target_and_file_times() {
    let ctx = ArtifactContext {
        file_id: t("lnk-xp"),
        file_path: "notepad-xp.lnk".into(),
        reader: Box::new(std::io::Cursor::new(parser_fixtures::bytes(
            "notepad-xp.lnk",
        ))),
    };
    let mut sink = VecSink::new();
    let report = LnkExtractor
        .run(ctx, &mut sink)
        .expect("parse public LNK fixture");
    assert_eq!(report.artifacts_found, 1);
    assert_eq!(report.timeline_events, 3);
    let attrs = &sink.artifacts[0].attrs;
    assert_eq!(attrs["target_path"], "C:\\WINDOWS\\system32\\notepad.exe");
    assert_eq!(attrs["file_size"], 69120);
    assert_eq!(attrs["creation_time"], "2008-04-14T12:00:00+00:00");
    assert_eq!(attrs["write_time"], "2008-04-14T12:00:00+00:00");
    assert_eq!(attrs["access_time"], "2016-01-13T11:21:06.109375+00:00");
}

#[test]
fn registry_runs_a_native_parser_with_borrowed_evidence_bytes() {
    let data = parser_fixtures::bytes("notepad-xp.lnk");
    let original = data.as_slice();
    let mut registry = ExtractorRegistry::new();
    registry.register(Box::new(LnkExtractor));
    let extractors = registry.find_for_path("notepad-xp.lnk");
    assert_eq!(extractors.len(), 1);
    for extractor in extractors {
        let context = ArtifactContext {
            file_id: t("borrowed-lnk"),
            file_path: "notepad-xp.lnk".into(),
            reader: Box::new(std::io::Cursor::new(original)),
        };
        let mut sink = VecSink::new();
        let report = extractor
            .run(context, &mut sink)
            .expect("parse borrowed LNK");
        assert_eq!(report.artifacts_found, 1);
        assert_eq!(report.timeline_events, 3);
        assert_eq!(sink.artifacts[0].source_object_id, Some(t("borrowed-lnk")),);
        assert_eq!(
            sink.artifacts[0].attrs["target_path"],
            "C:\\WINDOWS\\system32\\notepad.exe"
        );
    }
}

#[test]
fn lnk_wrong_clsid_and_truncated_fixed_header_are_rejected() {
    let valid = build_lnk(None, None, None, 1);
    let mut wrong_clsid = valid.clone();
    wrong_clsid[4..20].fill(0);
    for bytes in [wrong_clsid, valid[..20].to_vec()] {
        let ctx = ArtifactContext {
            file_id: t("lnk-invalid"),
            file_path: "invalid.lnk".into(),
            reader: Box::new(std::io::Cursor::new(bytes)),
        };
        let mut sink = VecSink::new();
        assert!(LnkExtractor.run(ctx, &mut sink).is_err());
        assert!(sink.artifacts.is_empty());
    }
}

#[test]
fn recycle_bin_public_versions_preserve_original_size_path_and_time() {
    for (name, size, path, timestamp) in [
        (
            "recycle_v1.bin",
            999,
            "C:\\temp\\oldfile.txt",
            "2015-06-01T00:00:00+00:00",
        ),
        (
            "recycle_v2.bin",
            1234,
            "C:\\Users\\victim\\Documents\\secret plan.docx",
            "2024-01-15T10:30:00+00:00",
        ),
    ] {
        let ctx = ArtifactContext {
            file_id: t(name),
            file_path: format!("$RECYCLE.BIN/S-1-5-21/$I{name}"),
            reader: Box::new(std::io::Cursor::new(parser_fixtures::bytes(name))),
        };
        let mut sink = VecSink::new();
        let report = RecycleBinExtractor
            .run(ctx, &mut sink)
            .expect("parse public recycle index");
        assert_eq!(report.timeline_events, 1);
        assert_eq!(sink.artifacts[0].attrs["recovered_file_size"], size);
        assert_eq!(sink.artifacts[0].attrs["original_path"], path);
        assert_eq!(sink.timeline_events[0].timestamp.to_rfc3339(), timestamp);
    }
}

#[test]
fn extractor_registry_matches_by_path() {
    let mut reg = ExtractorRegistry::new();
    reg.register(Box::new(PrefetchExtractor));
    reg.register(Box::new(LnkExtractor));
    reg.register(Box::new(RecycleBinExtractor));

    assert_eq!(reg.find_for_path("CMD.EXE-1234.pf").len(), 1);
    assert_eq!(reg.find_for_path("shortcut.lnk").len(), 1);
    assert_eq!(reg.find_for_path("$Recycle.Bin/$Iabc.exe").len(), 1);
    assert_eq!(reg.find_for_path("notes.txt").len(), 0);
}
