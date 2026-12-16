#[path = "registry_browser_service/budget.rs"]
mod budget;
#[path = "registry_browser_service/e01.rs"]
mod e01;
#[path = "support/registry_browser_case.rs"]
mod fixture;
#[path = "support/registry_hive_entry.rs"]
mod hive_entry_fixture;
#[path = "support/registry_browser_hive.rs"]
mod hive_fixture;
#[path = "registry_browser_service/log_e01.rs"]
mod log_e01;
#[path = "registry_browser_service/log_service.rs"]
mod log_service;
use analysis_core::registry_browser_service::*;
use domain::registry_browser::*;

#[test]
fn source_bound_sessions_read_once_and_reject_foreign_ids_cursors_and_generations() {
    let case = fixture::BrowserCase::new();
    let registry = RegistryBrowserRegistry::default();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let bytes = hive_fixture::hive_bytes();
    std::fs::write(evidence.join("SOFTWARE"), &bytes).unwrap();
    std::fs::write(evidence.join("NTUSER.DAT"), &bytes).unwrap();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let source = case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            hive_entry_fixture::hive_entry(
                &source,
                &case.active.meta.id.0,
                "source-a",
                "hive-1",
                "SOFTWARE",
                bytes.len() as u64,
            );
            hive_entry_fixture::hive_entry(
                &source,
                &case.active.meta.id.0,
                "source-a",
                "hive-2",
                "NTUSER.DAT",
                bytes.len() as u64,
            );
            fixture::entry(
                &source,
                "source-a",
                "unindexed-hive",
                "Windows/System32/config/SECURITY",
                bytes.len() as u64,
            );
            let foreign = case.source(
                conn,
                "source-b",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            hive_entry_fixture::hive_entry(
                &foreign,
                &case.active.meta.id.0,
                "source-b",
                "hive-1",
                "SOFTWARE",
                bytes.len() as u64,
            );
            fixture::publish(&source, "source-a");
            fixture::publish(&foreign, "source-b");
            let ctx = case.context(conn);
            let page = list_hives(
                &registry,
                &ctx,
                RegistryHiveListRequest {
                    source: case.source_revision(conn, "source-a"),
                    limit: 1,
                    cursor: None,
                },
                transport::registry_browser::sizing(),
            )
            .unwrap();
            assert_eq!(page.coverage.declared_count, 2);
            assert!(page.next_cursor.is_some());
            assert!(list_hives(
                &registry,
                &ctx,
                RegistryHiveListRequest {
                    source: case.source_revision(conn, "source-b"),
                    limit: 1,
                    cursor: page.next_cursor.clone()
                },
                transport::registry_browser::sizing(),
            )
            .is_err());
            let next = list_hives(
                &registry,
                &ctx,
                RegistryHiveListRequest {
                    source: case.source_revision(conn, "source-a"),
                    limit: 1,
                    cursor: page.next_cursor,
                },
                transport::registry_browser::sizing(),
            )
            .unwrap();
            assert_eq!(next.hives.len(), 1);
            let session = open_hive(
                &registry,
                &ctx,
                RegistryHiveOpenRequest {
                    file_ref: page.hives[0].file_ref.clone(),
                    view: RegistryHiveView::Base,
                },
            )
            .unwrap();
            assert_eq!(session.source.source_revision, page.source_revision);
            let mut value_id = None;
            for _ in 0..3 {
                let key = resolve_key(
                    &registry,
                    &ctx,
                    RegistryKeyResolveRequest {
                        session_id: session.session_id.clone(),
                        key_path: "".into(),
                    },
                )
                .unwrap();
                let values = list_values(
                    &registry,
                    &ctx,
                    RegistryValuesRequest {
                        session_id: session.session_id.clone(),
                        key_id: key.key_id.clone(),
                        limit: 10,
                        cursor: None,
                    },
                    transport::registry_browser::sizing(),
                )
                .unwrap();
                assert_eq!(values.values.len(), 1);
                assert_eq!(values.values[0].name, "");
                if let Some(previous) = &value_id {
                    assert_eq!(previous, &values.values[0].value_id);
                }
                value_id = Some(values.values[0].value_id.clone());
                let range = read_value_range(
                    &registry,
                    &ctx,
                    RegistryValueRangeRequest {
                        session_id: session.session_id.clone(),
                        key_id: key.key_id,
                        value_id: values.values[0].value_id.clone(),
                        offset: 0,
                        length: 65536,
                    },
                )
                .unwrap();
                assert_eq!(range.bytes, 42u32.to_le_bytes());
                assert_eq!(range.decoded_text.as_deref(), Some("42"));
            }
            assert_eq!(registry.stats().unwrap().hive_reads, 1);
            let foreign_case_id = domain::CaseId("different-case".into());
            let foreign_ctx = RegistryBrowserContext {
                case_id: &foreign_case_id,
                ..case.context(conn)
            };
            assert!(matches!(
                resolve_key(
                    &registry,
                    &foreign_ctx,
                    RegistryKeyResolveRequest {
                        session_id: session.session_id.clone(),
                        key_path: "".into()
                    }
                ),
                Err(RegistryBrowserError::ExpiredSession)
            ));
            assert_eq!(
                source_for_session(&registry, &ctx, &session.session_id).unwrap(),
                session.source
            );
            let invalid = RegistryValuesRequest {
                session_id: session.session_id.clone(),
                key_id: "arbitrary-cell-offset".into(),
                limit: 10,
                cursor: None,
            };
            assert!(list_values(
                &registry,
                &ctx,
                invalid,
                transport::registry_browser::sizing()
            )
            .is_err());
            case.preview
                .invalidate_source(&case.active.meta.id.0, "source-a")
                .unwrap();
            assert!(matches!(
                resolve_key(
                    &registry,
                    &ctx,
                    RegistryKeyResolveRequest {
                        session_id: session.session_id.clone(),
                        key_path: "".into()
                    }
                ),
                Err(RegistryBrowserError::ExpiredSession)
            ));
            close_hive(
                &registry,
                &case.active.meta.id.0,
                RegistryHiveCloseRequest {
                    session_id: session.session_id,
                },
            )
            .unwrap();
            assert_eq!(registry.stats().unwrap().session_count, 0);
            for _ in 0..9 {
                open_hive(
                    &registry,
                    &ctx,
                    RegistryHiveOpenRequest {
                        file_ref: page.hives[0].file_ref.clone(),
                        view: RegistryHiveView::Base,
                    },
                )
                .unwrap();
            }
            assert_eq!(registry.stats().unwrap().session_count, 8);
            registry
                .invalidate_source(&case.active.meta.id.0, "source-a")
                .unwrap();
            assert_eq!(registry.stats().unwrap().retained_bytes, 0);
            registry.invalidate_case(&case.active.meta.id.0).unwrap();
            Ok(())
        })
        .unwrap();
    assert_eq!(std::fs::read(evidence.join("SOFTWARE")).unwrap(), bytes);
}

#[test]
fn hive_pages_reuse_one_bounded_snapshot_without_repeating_catalog_scans() {
    use persistence_source::store::instrumentation;

    let case = fixture::BrowserCase::new();
    let registry = RegistryBrowserRegistry::default();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let bytes = hive_fixture::hive_bytes();
    case.active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let source = case.source(
                conn,
                "paged-source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            for name in ["FIRST", "SECOND", "THIRD"] {
                std::fs::write(evidence.join(name), &bytes).unwrap();
                hive_entry_fixture::hive_entry(
                    &source,
                    &case.active.meta.id.0,
                    "paged-source",
                    name,
                    name,
                    bytes.len() as u64,
                );
            }
            fixture::publish(&source, "paged-source");
            let ctx = case.context(conn);
            instrumentation::enable();
            instrumentation::reset();
            let first = list_hives(
                &registry,
                &ctx,
                RegistryHiveListRequest {
                    source: case.source_revision(conn, "paged-source"),
                    limit: 1,
                    cursor: None,
                },
                transport::registry_browser::sizing(),
            )
            .unwrap();
            assert!(instrumentation::snapshot().scan_calls > 0);
            assert_eq!(first.hives[0].name, "FIRST");
            assert_eq!(first.coverage.declared_count, 3);
            let retained = registry.stats().unwrap().retained_bytes;
            assert!(retained > 0);

            instrumentation::reset();
            let request = RegistryHiveListRequest {
                source: case.source_revision(conn, "paged-source"),
                limit: 1,
                cursor: first.next_cursor,
            };
            let second = list_hives(
                &registry,
                &ctx,
                request.clone(),
                transport::registry_browser::sizing(),
            )
            .unwrap();
            let repeated = list_hives(
                &registry,
                &ctx,
                request,
                transport::registry_browser::sizing(),
            )
            .unwrap();
            let third_request = RegistryHiveListRequest {
                source: case.source_revision(conn, "paged-source"),
                limit: 1,
                cursor: second.next_cursor,
            };
            let third = list_hives(
                &registry,
                &ctx,
                third_request.clone(),
                transport::registry_browser::sizing(),
            )
            .unwrap();
            assert_eq!(second.hives[0].name, "SECOND");
            assert_eq!(second.hives, repeated.hives);
            assert_eq!(third.hives[0].name, "THIRD");
            assert!(third.next_cursor.is_none());
            assert_eq!(instrumentation::snapshot().scan_calls, 0);
            assert_eq!(registry.stats().unwrap().retained_bytes, retained);

            case.preview
                .invalidate_source(&case.active.meta.id.0, "paged-source")
                .unwrap();
            assert!(list_hives(
                &registry,
                &ctx,
                third_request,
                transport::registry_browser::sizing()
            )
            .is_err());
            registry
                .invalidate_source(&case.active.meta.id.0, "paged-source")
                .unwrap();
            assert_eq!(registry.stats().unwrap().retained_bytes, 0);
            Ok(())
        })
        .unwrap();
}
