use super::{invalid, primitives, DtoResult};
use crate::dto::structure_run::coverage_summary::StructureCoverageDetailsDto as Coverage;

pub(super) fn bytes(coverage: &Coverage) -> DtoResult<(bool, bool)> {
    let Coverage::Bytes {
        target_size,
        requested_bytes,
        verified_bytes,
        native_hole_bytes,
        unknown_bytes,
        unreadable_bytes,
        requested,
        verified,
        native_holes,
        unknown,
        unreadable,
    } = coverage
    else {
        return Err(invalid());
    };
    let size = primitives::decimal(target_size)?;
    for (count, ranges) in [
        (requested_bytes, requested),
        (verified_bytes, verified),
        (native_hole_bytes, native_holes),
        (unknown_bytes, unknown),
        (unreadable_bytes, unreadable),
    ] {
        let bytes = ranges.iter().try_fold(0u64, |sum, range| {
            let (start, length) = primitives::byte_range(range)?;
            if start.checked_add(length).is_none_or(|end| end > size) {
                return Err(invalid());
            }
            sum.checked_add(length).ok_or_else(invalid)
        })?;
        if primitives::decimal(count)? != bytes {
            return Err(invalid());
        }
    }
    Ok((
        primitives::decimal(unknown_bytes)? == 0 && primitives::decimal(unreadable_bytes)? == 0,
        primitives::decimal(verified_bytes)? > 0 || primitives::decimal(native_hole_bytes)? > 0,
    ))
}

pub(super) fn namespace(coverage: &Coverage) -> DtoResult<(bool, bool)> {
    let Coverage::Namespace {
        context,
        root_id,
        query_sha256,
        ordering_id,
        verified_objects,
        verified_pages,
        observed_pages,
        verified_eof,
        eof_witness_sha256,
        next_cursor,
    } = coverage
    else {
        return Err(invalid());
    };
    primitives::context(context)?;
    primitives::text(root_id)?;
    primitives::digest(query_sha256)?;
    primitives::text(ordering_id)?;
    primitives::decimal(verified_objects)?;
    let pages = primitives::decimal(verified_pages)?;
    if pages > primitives::decimal(observed_pages)?
        || *verified_eof != eof_witness_sha256.is_some()
        || *verified_eof && next_cursor.is_some()
    {
        return Err(invalid());
    }
    if let Some(witness) = eof_witness_sha256 {
        primitives::digest(witness)?;
    }
    if let Some(cursor) = next_cursor {
        primitives::text(cursor)?;
    }
    Ok((*verified_eof, pages > 0))
}

pub(super) fn keys(coverage: &Coverage) -> DtoResult<(bool, bool)> {
    let Coverage::Keys {
        context,
        comparator_id,
        sort_key_encoding_id,
        ordering_witness_sha256,
        requested,
        verified,
        tombstones,
        unknown,
        unreadable,
    } = coverage
    else {
        return Err(invalid());
    };
    primitives::context(context)?;
    primitives::text(comparator_id)?;
    primitives::text(sort_key_encoding_id)?;
    primitives::digest(ordering_witness_sha256)?;
    if requested.is_empty() {
        return Err(invalid());
    }
    for range in requested
        .iter()
        .chain(verified)
        .chain(tombstones)
        .chain(unknown)
        .chain(unreadable)
    {
        primitives::key_range(range)?;
    }
    Ok((
        unknown.is_empty() && unreadable.is_empty(),
        !verified.is_empty() || !tombstones.is_empty(),
    ))
}

pub(super) fn events(coverage: &Coverage) -> DtoResult<(bool, bool)> {
    let Coverage::Events {
        context,
        sequence_domain,
        native_ordering_id,
        ordering,
        requested,
        verified,
        native_gaps,
        unknown,
        unreadable,
        event_clock,
        observation_clock,
        receipt_clock,
    } = coverage
    else {
        return Err(invalid());
    };
    primitives::context(context)?;
    primitives::text(sequence_domain)?;
    primitives::text(native_ordering_id)?;
    primitives::ordering(ordering)?;
    if requested.is_empty() {
        return Err(invalid());
    }
    for range in requested
        .iter()
        .chain(verified)
        .chain(native_gaps)
        .chain(unknown)
        .chain(unreadable)
    {
        primitives::sequence(range)?;
    }
    for value in [event_clock, observation_clock, receipt_clock]
        .into_iter()
        .flatten()
    {
        primitives::clock(value)?;
    }
    if ordering == "event_time" && event_clock.is_none()
        || ordering == "observation_time" && observation_clock.is_none()
        || ordering == "receipt_time" && receipt_clock.is_none()
    {
        return Err(invalid());
    }
    Ok((
        unknown.is_empty() && unreadable.is_empty(),
        !verified.is_empty() || !native_gaps.is_empty(),
    ))
}

pub(super) fn runtime(coverage: &Coverage) -> DtoResult<(bool, bool)> {
    let Coverage::Runtime {
        context,
        snapshot_id,
        requested_components,
        captured_components,
        not_captured_components,
        unavailable_components,
        unknown_components,
        requested,
        captured,
        not_captured,
        unavailable,
        unknown,
    } = coverage
    else {
        return Err(invalid());
    };
    primitives::context(context)?;
    primitives::text(snapshot_id)?;
    for (count, components) in [
        (requested_components, requested),
        (captured_components, captured),
        (not_captured_components, not_captured),
        (unavailable_components, unavailable),
        (unknown_components, unknown),
    ] {
        if primitives::decimal(count)? != components.len() as u64 {
            return Err(invalid());
        }
        for value in components {
            primitives::component(value)?;
        }
    }
    Ok((
        not_captured.is_empty() && unavailable.is_empty() && unknown.is_empty(),
        !captured.is_empty(),
    ))
}
