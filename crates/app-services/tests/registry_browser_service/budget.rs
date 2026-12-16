use super::fixture;

#[path = "../support/registry_budget_hive.rs"]
mod hive_fixture;

use analysis_core::registry_browser_service::{
    list_subkeys, list_values, open_hive, search_hive, RegistryBrowserError,
    RegistryBrowserRegistry,
};
use domain::error::ServiceErrorCategory;
use domain::registry_browser::{
    RegistryHiveOpenRequest, RegistryHiveView, RegistryItemReadState, RegistrySearchRequest,
    RegistrySubkeysRequest, RegistryValuesRequest, MAX_REGISTRY_PAGE_BYTES,
};
use std::collections::BTreeSet;
use transport::registry_browser as codec;

fn with_hive(
    bytes: Vec<u8>,
    operation: impl FnOnce(
        &RegistryBrowserRegistry,
        &analysis_core::registry_browser_service::RegistryBrowserContext<'_>,
        &domain::registry_browser::RegistryHiveSession,
    ),
) {
    let case = fixture::BrowserCase::new();
    let path = case.temp.path().join("budget-evidence");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("SOFTWARE"), &bytes).unwrap();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let source = case.source(
                connection,
                "budget-source",
                &path,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(
                &source,
                "budget-source",
                "hive",
                "SOFTWARE",
                bytes.len() as u64,
            );
            fixture::publish(&source, "budget-source");
            let context = case.context(connection);
            let registry = RegistryBrowserRegistry::default();
            let session = open_hive(
                &registry,
                &context,
                RegistryHiveOpenRequest {
                    file_ref: case.file_reference(connection, "budget-source", "hive"),
                    view: RegistryHiveView::Base,
                },
            )
            .unwrap();
            operation(&registry, &context, &session);
            assert_eq!(registry.stats().unwrap().hive_reads, 1);
            Ok(())
        })
        .unwrap();
    assert_eq!(std::fs::read(path.join("SOFTWARE")).unwrap(), bytes);
}

#[test]
fn unicode_subkey_pages_obey_the_encoded_budget_and_resume_before_the_unreturned_item() {
    let mut hive = hive_fixture::Hive::new();
    let mut children = (0..200)
        .map(|index| hive.key(&format!("{index:03}{}", "证".repeat(8192)), &[], &[]))
        .collect::<Vec<_>>();
    children.insert(7, u32::MAX - 15);
    let root = hive.key("ROOT", &children, &[]);
    with_hive(hive.finish(root), |registry, context, session| {
        let mut cursor = None;
        let mut offsets = BTreeSet::new();
        let mut pages = 0;
        let mut corrupt = 0;
        loop {
            let page = list_subkeys(
                registry,
                context,
                RegistrySubkeysRequest {
                    session_id: session.session_id.clone(),
                    key_id: session.root_key.key_id.clone(),
                    limit: 200,
                    cursor,
                },
                codec::sizing(),
            )
            .unwrap();
            assert!(!page.keys.is_empty());
            assert_eq!(page.coverage.declared_count, 201);
            assert_eq!(page.coverage.returned_count as usize, page.keys.len());
            assert!(page.keys.iter().all(|key| offsets.insert(key.cell_offset)));
            corrupt += page
                .keys
                .iter()
                .filter(|key| key.read_state == RegistryItemReadState::Corrupt)
                .count();
            if pages == 0 {
                assert!(page.keys.len() < 200);
            }
            cursor = page.next_cursor.clone();
            assert!(codec::subkeys_response(Ok(page)).len() <= MAX_REGISTRY_PAGE_BYTES);
            pages += 1;
            if cursor.is_none() {
                break;
            }
        }
        assert!(pages > 1);
        assert_eq!(offsets.len(), 201);
        assert_eq!(corrupt, 1);
        assert!(children.iter().all(|offset| offsets.contains(offset)));
    });
}

#[test]
fn unicode_value_pages_keep_every_value_and_repeat_the_same_binary_page() {
    let mut hive = hive_fixture::Hive::new();
    let values = (0..200)
        .map(|index| hive.value(&format!("{index:03}{}", "值".repeat(16384))))
        .collect::<Vec<_>>();
    let root = hive.key("ROOT", &[], &values);
    with_hive(hive.finish(root), |registry, context, session| {
        let request = RegistryValuesRequest {
            session_id: session.session_id.clone(),
            key_id: session.root_key.key_id.clone(),
            limit: 200,
            cursor: None,
        };
        let first = list_values(registry, context, request.clone(), codec::sizing()).unwrap();
        assert!(first.values.len() < 200);
        let repeated = list_values(registry, context, request.clone(), codec::sizing()).unwrap();
        assert_eq!(
            codec::values_response(Ok(first.clone())),
            codec::values_response(Ok(repeated))
        );
        let mut cursor = None;
        let mut offsets = BTreeSet::new();
        loop {
            let page = list_values(
                registry,
                context,
                RegistryValuesRequest {
                    cursor,
                    ..request.clone()
                },
                codec::sizing(),
            )
            .unwrap();
            assert!(!page.values.is_empty());
            assert_eq!(page.coverage.declared_count, 200);
            assert!(page
                .values
                .iter()
                .all(|value| offsets.insert(value.cell_offset)));
            assert!(page.values.iter().all(|value| value.preview == "42"));
            cursor = page.next_cursor.clone();
            assert!(codec::values_response(Ok(page)).len() <= MAX_REGISTRY_PAGE_BYTES);
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(offsets.len(), 200);
        assert!(values.iter().all(|offset| offsets.contains(offset)));
    });
}

#[test]
fn complete_unicode_search_returns_all_hits_or_an_explicit_size_error() {
    for count in [32, 128] {
        let mut hive = hive_fixture::Hive::new();
        let values = (0..count)
            .map(|index| hive.value(&format!("match-{index:03}{}", "搜".repeat(16384))))
            .collect::<Vec<_>>();
        let root = hive.key("ROOT", &[], &values);
        with_hive(hive.finish(root), |registry, context, session| {
            let result = search_hive(
                registry,
                context,
                RegistrySearchRequest {
                    session_id: session.session_id.clone(),
                    query: "match".into(),
                },
                codec::sizing(),
            );
            if count == 128 {
                let error = result.unwrap_err();
                assert!(matches!(error, RegistryBrowserError::TooLarge));
                assert_eq!(error.code(), Some("registryResponseTooLarge"));
                assert_eq!(error.recoverable(), Some(false));
            } else {
                let page = result.unwrap();
                assert_eq!(page.hits.len(), count);
                assert_eq!(page.total_matches, count as u64);
                assert!(!page.truncated);
                assert!(page.complete);
                assert!(codec::search_response(Ok(page)).len() <= MAX_REGISTRY_PAGE_BYTES);
            }
        });
    }
}
