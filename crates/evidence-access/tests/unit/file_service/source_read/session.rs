use super::*;
use domain::DataSourceKind;
use source_kernel::resources::Resources;
use std::io::Read;

use crate::tests::registered_source as fixture;

fn scope(
    fixture: &fixture::Fixture,
    reference: &domain::structure::SourceRevisionRef,
) -> SourceReadScope {
    crate::source_runtime::content::acquire_catalog_scope(
        &fixture.conn,
        fixture.root.path(),
        reference,
    )
    .unwrap()
}

#[test]
fn configured_sessions_retain_the_original_scope_and_release_connection_permits() {
    let fixture = fixture::Fixture::new();
    let bytes = fixture::bytes();
    let reference = fixture.source("session-source", &bytes, &[]);
    let scope = scope(&fixture, &reference);
    // The fixture is a small plain RAW, not a maximum-size virtual disk.
    let preparation = Resources {
        bytes: 4 * source_kernel::resources::MIB,
        metadata: source_kernel::resources::MIB,
        handles: 2,
        ..Default::default()
    };
    let reservation = crate::file_service::source_read::cache_limits::reservation();
    let budget = source_kernel::resources::global_pool()
        .bounded_scope(
            Resources {
                bytes: preparation.bytes + reservation.bytes,
                metadata: preparation.metadata,
                handles: preparation.handles + reservation.handles,
                readers: 2,
                workers: 2,
                cpu: 2,
                catalogs: 2,
                io_domains: 2,
            },
            None,
        )
        .unwrap();
    let pool = budget.pool();
    let _routing = pool.enter();
    let mut session = SourceReadSession::open_bound(fixture.root.path(), scope.clone())
        .unwrap()
        .configured(|context| {
            context.require_read_scope(&scope)?;
            Ok(context)
        })
        .unwrap();
    assert_eq!(pool.snapshot().0.handles, reservation.handles);
    for _ in 0..2 {
        let actual = session
            .with_context(|context| {
                context.require_read_scope(&scope)?;
                let mut reader = context
                    .open_source_path(&fixture.path("session-source"), &DataSourceKind::Raw)?;
                let mut actual = Vec::new();
                reader.read_to_end(&mut actual)?;
                Ok(actual)
            })
            .unwrap();
        assert_eq!(actual, bytes);
    }
    drop(session);
    assert_eq!(pool.snapshot().0.handles, 0);
    assert_eq!(pool.snapshot().0.bytes, 0);
}

#[test]
fn source_replacement_rejects_reused_sessions_and_already_open_streams() {
    let fixture = fixture::Fixture::new();
    let bytes = fixture::bytes();
    let reference = fixture.source("session-source", &bytes, &[]);
    let scope = scope(&fixture, &reference);
    let mut session = SourceReadSession::open_bound(fixture.root.path(), scope.clone()).unwrap();
    let mut reader = session
        .with_context(|context| {
            context.open_source_path(&fixture.path("session-source"), &DataSourceKind::Raw)
        })
        .unwrap();
    let mut first = [0; 32];
    reader.read_exact(&mut first).unwrap();
    assert_eq!(first, bytes[..32]);
    fixture.revise(&reference);
    let mut second = [255; 32];
    assert!(reader.read(&mut second).is_err());
    assert_eq!(second, [0; 32]);
    assert!(session
        .with_context(|context| {
            context.open_source_path(&fixture.path("session-source"), &DataSourceKind::Raw)
        })
        .is_err());
    assert!(SourceReadSession::open_bound(fixture.root.path(), scope).is_err());
}

#[test]
fn bound_contexts_reject_another_source_database_and_another_case_database() {
    let fixture = fixture::Fixture::new();
    let reference = fixture.source("session-source", &fixture::bytes(), &[]);
    fixture.source("another-source", &fixture::bytes(), &[]);
    let scope = scope(&fixture, &reference);
    let foreign = persistence_source::control::open_registered_source_db_read_only(
        &fixture.conn,
        fixture.root.path(),
        &domain::DataSourceId("another-source".into()),
    )
    .unwrap();
    assert!(SourceReadContext::new_bound(
        &foreign,
        &fixture.conn,
        fixture.root.path(),
        scope.clone(),
    )
    .is_err());
    let source = persistence_source::control::open_registered_source_db_read_only(
        &fixture.conn,
        fixture.root.path(),
        &domain::DataSourceId(reference.source_id.clone()),
    )
    .unwrap();
    let foreign_case = fixture::Fixture::new();
    assert!(
        SourceReadContext::new_bound(&source, &foreign_case.conn, fixture.root.path(), scope,)
            .is_err()
    );
}

#[test]
fn bound_contexts_accept_identical_catalog_successors_and_reject_changed_catalogs() {
    use crate::tests::successor;
    use persistence_source::control as generation;
    use persistence_source::store;

    let fixture = fixture::Fixture::new();
    let bytes = fixture::bytes();
    let reference = fixture.source("catalog-successor", &bytes, &[]);
    let read_scope = scope(&fixture, &reference);
    let captured_generation = read_scope.generation_name().unwrap().to_owned();
    let source_id = domain::DataSourceId(reference.source_id.clone());
    let writer = persistence_source::control::open_registered_source_db(
        &fixture.conn,
        fixture.root.path(),
        &source_id,
    )
    .unwrap();
    let mut session =
        SourceReadSession::open_bound(fixture.root.path(), read_scope.clone()).unwrap();

    successor::publish(&writer, |_| {});

    let successor_generation = generation::generation_name(&writer).unwrap();
    assert_ne!(successor_generation, captured_generation);
    read_scope.validate_cached().unwrap();
    let reader = persistence_source::control::open_registered_source_db_read_only(
        &fixture.conn,
        fixture.root.path(),
        &source_id,
    )
    .unwrap();
    assert_eq!(
        generation::generation_name(&reader).unwrap(),
        successor_generation
    );
    let mut context = SourceReadContext::new_bound(
        &reader,
        &fixture.conn,
        fixture.root.path(),
        read_scope.clone(),
    )
    .expect("the current successor preserves the captured immutable catalog");
    context
        .flush_derived_filesystem_locators(&writer)
        .expect("the same catalog permits its explicitly supplied writer");
    let actual = session
        .with_context(|context| {
            assert_eq!(
                generation::generation_name(&context.source_connection())?,
                captured_generation,
            );
            context.flush_derived_filesystem_locators(&writer)?;
            let mut actual = Vec::new();
            context
                .open_source_path(&fixture.path("catalog-successor"), &DataSourceKind::Raw)?
                .read_to_end(&mut actual)?;
            Ok(actual)
        })
        .unwrap();
    assert_eq!(actual, bytes);

    successor::publish(&writer, |target| {
        target
            .write_envelope(
                persistence_source::test_fixtures::KeyspaceName::CatalogRecords,
                b"changed-catalog".to_vec(),
                &persistence_source::test_fixtures::VersionedEnvelope::new(
                    "catalog_record",
                    1,
                    "changed",
                    &source_id.0,
                    1,
                    b"different immutable catalog content".to_vec(),
                ),
                store::PersistMode::SyncAll,
            )
            .unwrap();
    });

    assert!(
        SourceReadContext::new_bound(&writer, &fixture.conn, fixture.root.path(), read_scope,)
            .is_err()
    );
    assert!(context.flush_derived_filesystem_locators(&writer).is_err());
    assert!(session
        .with_context(|context| context.flush_derived_filesystem_locators(&writer))
        .is_err());
}
