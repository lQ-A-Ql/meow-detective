use std::{
    io,
    path::Path,
    sync::{Arc, Mutex},
};

use domain::structure::{AcquisitionId, SourceRevisionRef};
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseReadSession;

use super::{snapshot, Database, Scope, SourceReadLease, SourceReadScope};

struct Capture {
    dependencies: Vec<SourceRevisionRef>,
    acquisition_id: AcquisitionId,
    reservation: crate::resource_budget::ResourcePermit,
    leases: Vec<SourceReadLease>,
    snapshot: snapshot::ScopeSnapshot,
}

pub(super) fn acquire(
    case_root: &Path,
    source: &SourceRevisionRef,
    fixed_dependencies: &[SourceRevisionRef],
    physical_content: bool,
    published_generation: Option<(&str, &str)>,
) -> io::Result<SourceReadScope> {
    let mut connection =
        CaseReadSession::open(&case_root.join("app.db")).map_err(io::Error::other)?;
    let capture = snapshot::read_snapshot(&mut connection, |transaction| {
        capture(
            transaction,
            source,
            fixed_dependencies,
            physical_content,
            published_generation.is_some(),
        )
    })?;
    let fingerprint = snapshot::fingerprint(&capture.snapshot)?;
    let (generation, manifest_identity) = if physical_content {
        (None, fingerprint.clone())
    } else if let Some((name, expected_identity)) = published_generation {
        (
            Some(super::open_published_generation(
                &connection,
                case_root,
                source,
                name,
                expected_identity,
            )?),
            expected_identity.to_owned(),
        )
    } else {
        super::open_generation(&connection, case_root, source)?
    };
    let scope = SourceReadScope(Arc::new(Scope {
        database: Mutex::new(Database {
            connection,
            snapshot: capture.snapshot,
            data_version: None,
        }),
        source: source.clone(),
        acquisition_id: capture.acquisition_id,
        fingerprint,
        dependencies: capture.dependencies,
        leases: capture.leases,
        generation,
        manifest_identity,
        physical: Vec::new(),
        physical_content,
        published_generation: published_generation.is_some(),
        _reservation: capture.reservation,
    }));
    scope.validate_full()?;
    Ok(scope)
}

fn capture(
    transaction: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    fixed_dependencies: &[SourceRevisionRef],
    physical_content: bool,
    published_generation: bool,
) -> io::Result<Capture> {
    let revisions = SourceRevisionRepo::new(transaction);
    let dependencies = if published_generation {
        fixed_dependencies.to_vec()
    } else {
        revisions
            .dependency_revisions(source)
            .map_err(io::Error::other)?
    };
    let acquisition_id = revisions
        .find_revision(source)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other(super::SourceInvalidated))?
        .acquisition_id;
    let reservation = crate::resource_budget::global_pool()
        .try_acquire(
            crate::resource_budget::Resources {
                bytes: 64 * 1024 + dependencies.len() as u64 * 4096,
                ..Default::default()
            },
            None,
        )
        .map_err(crate::resource_budget::ResourceError::into_io)?;
    let leases = acquire_leases(
        source,
        &dependencies,
        physical_content,
        published_generation,
    );
    let snapshot = if physical_content {
        snapshot::capture_physical(transaction, source, &dependencies)?
    } else if published_generation {
        snapshot::capture_published_generation(transaction, source, &dependencies)?
    } else {
        snapshot::capture(transaction, source, &dependencies)?
    };
    Ok(Capture {
        dependencies,
        acquisition_id,
        reservation,
        leases,
        snapshot,
    })
}

fn acquire_leases(
    source: &SourceRevisionRef,
    dependencies: &[SourceRevisionRef],
    physical_content: bool,
    published_generation: bool,
) -> Vec<SourceReadLease> {
    if published_generation {
        return vec![SourceReadLease::acquire_published(
            &source.case_id,
            &source.source_id,
        )];
    }
    dependencies
        .iter()
        .map(|reference| {
            if physical_content {
                SourceReadLease::acquire_physical(&reference.case_id, &reference.source_id)
            } else {
                SourceReadLease::acquire(&reference.case_id, &reference.source_id)
            }
        })
        .collect()
}
