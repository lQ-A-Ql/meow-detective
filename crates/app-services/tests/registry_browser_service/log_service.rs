use super::{fixture, hive_fixture};

#[path = "../support/registry_logs.rs"]
mod logs;
use analysis_core::registry_browser_service::*;
use domain::registry_browser::*;
use prost::Message;

#[test]
fn recovered_sessions_bind_exact_source_logs_and_keep_base_bytes_separate() {
    let case = fixture::BrowserCase::new();
    let registry = RegistryBrowserRegistry::default();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let mut base = hive_fixture::hive_bytes();
    logs::seal(&mut base, 11, 10);
    let page = |number: u32| {
        let mut page = base[4096..4608].to_vec();
        page[140..144].copy_from_slice(&number.to_le_bytes());
        page
    };
    let a = logs::log(&base, 11, &[(0, page(3))]);
    let b = logs::log(&base, 10, &[(0, page(2))]);
    for (name, bytes) in [
        ("SOFTWARE", &base),
        ("SOFTWARE.LOG1", &a),
        ("SOFTWARE.LOG2", &b),
    ] {
        std::fs::write(evidence.join(name), bytes).unwrap();
    }
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let source = case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            for (id, path, size) in [
                ("hive", "SOFTWARE", base.len()),
                ("log1", "SOFTWARE.LOG1", a.len()),
                ("log2", "SOFTWARE.LOG2", b.len()),
                ("unrelated", "Other/SOFTWARE.LOG1", a.len()),
            ] {
                fixture::entry(&source, "source-a", id, path, size as u64);
            }
            let foreign = case.source(
                conn,
                "source-b",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(
                &foreign,
                "source-b",
                "wrong-log",
                "SOFTWARE.LOG1",
                a.len() as u64,
            );
            fixture::publish(&source, "source-a");
            fixture::publish(&foreign, "source-b");
            let ctx = case.context(conn);
            let base_session = open_hive(
                &registry,
                &ctx,
                RegistryHiveOpenRequest {
                    file_ref: case.file_reference(conn, "source-a", "hive"),
                    view: RegistryHiveView::Base,
                },
            )
            .unwrap();
            let recovered = open_hive(
                &registry,
                &ctx,
                RegistryHiveOpenRequest {
                    file_ref: case.file_reference(conn, "source-a", "hive"),
                    view: RegistryHiveView::Recovered,
                },
            )
            .unwrap();
            let report = recovered.recovery.as_ref().unwrap();
            assert_eq!(report.status, RegistryRecoveryStatus::Recovered);
            assert_eq!(report.applied_entries, 2);
            assert_ne!(report.base_sha256, report.result_sha256);
            assert_eq!(report.logs[0].file_id.as_deref(), Some("ds:source-a:log1"));
            assert_eq!(report.logs[1].file_id.as_deref(), Some("ds:source-a:log2"));
            assert_eq!(base_session.file_ref, recovered.file_ref);
            assert_eq!(
                recovered.file_ref,
                case.file_reference(conn, "source-a", "hive")
            );
            assert_eq!(
                base_session.source.source_revision,
                recovered.source.source_revision
            );
            assert_ne!(
                base_session.source.input_fingerprint,
                recovered.source.input_fingerprint
            );
            assert_eq!(
                report.logs[0].sha256.as_deref(),
                Some(infrastructure::hashing::sha256_bytes(&a).as_str())
            );
            assert_eq!(
                report.logs[1].sha256.as_deref(),
                Some(infrastructure::hashing::sha256_bytes(&b).as_str())
            );
            assert_eq!(report.logs[0].byte_length, Some(a.len() as u64));
            assert_eq!(report.logs[1].byte_length, Some(b.len() as u64));
            assert_ne!(base_session.root_key.key_id, recovered.root_key.key_id);
            for (session, expected) in [(&base_session, "42"), (&recovered, "3")] {
                for _ in 0..3 {
                    let page = list_values(
                        &registry,
                        &ctx,
                        RegistryValuesRequest {
                            session_id: session.session_id.clone(),
                            key_id: session.root_key.key_id.clone(),
                            limit: 10,
                            cursor: None,
                        },
                        transport::registry_browser::sizing(),
                    )
                    .unwrap();
                    let range = read_value_range(
                        &registry,
                        &ctx,
                        RegistryValueRangeRequest {
                            session_id: session.session_id.clone(),
                            key_id: session.root_key.key_id.clone(),
                            value_id: page.values[0].value_id.clone(),
                            offset: 0,
                            length: 65536,
                        },
                    )
                    .unwrap();
                    assert_eq!(range.decoded_text.as_deref(), Some(expected));
                }
            }
            assert_eq!(registry.stats().unwrap().hive_reads, 2);
            assert_eq!(registry.stats().unwrap().log_reads, 2);
            assert!(list_values(
                &registry,
                &ctx,
                RegistryValuesRequest {
                    session_id: recovered.session_id.clone(),
                    key_id: base_session.root_key.key_id.clone(),
                    limit: 10,
                    cursor: None
                },
                transport::registry_browser::sizing(),
            )
            .is_err());
            let cancelled = search_hive_with_cancel(
                &registry,
                &ctx,
                RegistrySearchRequest {
                    session_id: recovered.session_id.clone(),
                    query: "ROOT".into(),
                },
                &std::sync::atomic::AtomicBool::new(true),
                &|_, _| {},
                transport::registry_browser::sizing(),
            );
            assert!(matches!(
                cancelled,
                Err(RegistryBrowserError::Parser(
                    artifacts_windows::registry::browser::BrowserError::Cancelled
                ))
            ));
            assert_eq!(registry.stats().unwrap().session_count, 2);
            assert_eq!(
                resolve_key(
                    &registry,
                    &ctx,
                    RegistryKeyResolveRequest {
                        session_id: recovered.session_id.clone(),
                        key_path: String::new(),
                    }
                )
                .unwrap()
                .key_id,
                recovered.root_key.key_id,
            );
            let replacement = logs::log(&base, 11, &[(0, page(9))]);
            assert_eq!(replacement.len(), a.len());
            assert_ne!(replacement, a);
            std::fs::write(evidence.join("SOFTWARE.LOG1"), &replacement).unwrap();
            assert_eq!(
                std::fs::metadata(evidence.join("SOFTWARE.LOG1"))
                    .unwrap()
                    .len(),
                a.len() as u64
            );
            assert!(matches!(
                resolve_key(
                    &registry,
                    &ctx,
                    RegistryKeyResolveRequest {
                        session_id: recovered.session_id.clone(),
                        key_path: String::new(),
                    }
                ),
                Err(RegistryBrowserError::ExpiredSession),
            ));
            assert_eq!(registry.stats().unwrap().session_count, 1);
            assert_eq!(
                resolve_key(
                    &registry,
                    &ctx,
                    RegistryKeyResolveRequest {
                        session_id: base_session.session_id.clone(),
                        key_path: String::new(),
                    }
                )
                .unwrap()
                .key_id,
                base_session.root_key.key_id,
            );
            std::fs::write(evidence.join("SOFTWARE.LOG1"), &a).unwrap();
            registry.invalidate_case(&case.active.meta.id.0).unwrap();
            assert_eq!(registry.stats().unwrap().retained_bytes, 0);
            Ok(())
        })
        .unwrap();
    assert_eq!(std::fs::read(evidence.join("SOFTWARE")).unwrap(), base);
    assert_eq!(std::fs::read(evidence.join("SOFTWARE.LOG1")).unwrap(), a);
}

#[test]
fn dirty_hive_without_logs_fails_and_clean_hive_keeps_original_snapshot() {
    let case = fixture::BrowserCase::new();
    let registry = RegistryBrowserRegistry::default();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let mut dirty = hive_fixture::hive_bytes();
    logs::seal(&mut dirty, 2, 1);
    std::fs::write(evidence.join("SOFTWARE"), &dirty).unwrap();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let source = case.source(
                conn,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "hive", "SOFTWARE", dirty.len() as u64);
            fixture::publish(&source, "source");
            let ctx = case.context(conn);
            let request = || RegistryHiveOpenRequest {
                file_ref: case.file_reference(conn, "source", "hive"),
                view: RegistryHiveView::Recovered,
            };
            let error = open_hive(&registry, &ctx, request()).unwrap_err();
            let RegistryBrowserError::Recovery(report) = &error else {
                panic!("dirty hive without logs must return recovery details");
            };
            assert_eq!(report.status, RegistryRecoveryStatus::Failed);
            assert!(report
                .logs
                .iter()
                .all(|log| log.status == RegistryLogStatus::Missing));
            assert!(!report.diagnostic_codes.is_empty());
            let expected = serde_json::to_value(report).unwrap();
            let encoded = transport::registry_browser::session_response(Err(
                transport::CommandError::from_typed_service_error(error),
            ));
            let decoded = transport::proto::meow::registry::browser::v1::OpenHiveResponse::decode(
                encoded.as_slice(),
            )
            .unwrap();
            let Some(
                transport::proto::meow::registry::browser::v1::open_hive_response::Result::Error(
                    error,
                ),
            ) = decoded.result
            else {
                panic!("recovery failure must retain the error response branch");
            };
            assert_eq!(error.code, "recoveryFailed");
            let details = transport::attributes::json(error.details.unwrap()).unwrap();
            assert_eq!(details["recovery"], expected);
            assert_eq!(registry.stats().unwrap().session_count, 0);
            logs::seal(&mut dirty, 2, 2);
            std::fs::write(evidence.join("SOFTWARE"), &dirty).unwrap();
            let result = open_hive(&registry, &ctx, request()).unwrap();
            let report = result.recovery.unwrap();
            assert_eq!(report.status, RegistryRecoveryStatus::NotNeeded);
            assert_eq!(report.base_sha256, report.result_sha256);
            Ok(())
        })
        .unwrap();
}
