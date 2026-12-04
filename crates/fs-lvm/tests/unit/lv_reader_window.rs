use super::{plan_io_error, window_range};
use crate::{
    read_plan::{NativeLvRange, NativeLvReadPlanError, NativeLvReadPlanLimits},
    LvReader,
};

#[test]
fn one_span_policy_stops_at_the_next_native_sector_boundary() {
    let limits = NativeLvReadPlanLimits {
        max_visits: 64,
        max_spans: 1,
    };
    assert_eq!(
        window_range(511, 8192, limits).unwrap(),
        NativeLvRange::new(511, 1).unwrap()
    );
    assert_eq!(
        window_range(512, 8192, limits).unwrap(),
        NativeLvRange::new(512, 512).unwrap()
    );
    assert_eq!(
        window_range(513, 8192, limits).unwrap(),
        NativeLvRange::new(513, 511).unwrap()
    );
}

#[test]
fn two_span_policy_preserves_an_unaligned_partial_native_sector() {
    let limits = NativeLvReadPlanLimits {
        max_visits: 64,
        max_spans: 2,
    };
    assert_eq!(
        window_range(511, 8192, limits).unwrap(),
        NativeLvRange::new(511, 513).unwrap()
    );
    assert_eq!(
        window_range(512, 8192, limits).unwrap(),
        NativeLvRange::new(512, 1024).unwrap()
    );
}

#[test]
fn window_size_is_bounded_even_with_maximal_output_budget_and_logical_capacity() {
    let limits = NativeLvReadPlanLimits {
        max_visits: u64::MAX,
        max_spans: usize::MAX,
    };
    let range = window_range(17, u64::MAX, limits).unwrap();
    assert_eq!(range.length, LvReader::MAX_WINDOW_BYTES);
    assert_eq!(
        window_range(u64::MAX - 3, u64::MAX, limits).unwrap(),
        NativeLvRange::new(u64::MAX - 3, 3).unwrap()
    );
}

#[test]
fn empty_eof_and_invalid_window_requests_have_exact_mathematical_results() {
    let limits = NativeLvReadPlanLimits::STANDARD;
    assert_eq!(
        window_range(0, 0, limits).unwrap(),
        NativeLvRange::new(0, 0).unwrap()
    );
    assert!(matches!(
        window_range(1, 0, limits),
        Err(NativeLvReadPlanError::OutOfBounds)
    ));
    assert!(matches!(
        window_range(
            0,
            512,
            NativeLvReadPlanLimits {
                max_visits: 0,
                max_spans: 1
            }
        ),
        Err(NativeLvReadPlanError::InvalidLimits)
    ));
    assert!(matches!(
        window_range(
            0,
            512,
            NativeLvReadPlanLimits {
                max_visits: 1,
                max_spans: 0
            }
        ),
        Err(NativeLvReadPlanError::InvalidLimits)
    ));
}

#[test]
fn mapping_budget_failures_keep_their_typed_payload_and_resource_category() {
    for failure in [
        NativeLvReadPlanError::TraversalLimit {
            required: 65,
            limit: 64,
        },
        NativeLvReadPlanError::SpanLimit {
            required: 2,
            limit: 1,
        },
        NativeLvReadPlanError::ReadBytesLimit {
            required: 4097,
            limit: 4096,
        },
    ] {
        let error = plan_io_error(failure);
        assert_eq!(error.kind(), std::io::ErrorKind::OutOfMemory);
        assert!(matches!(
            error
                .get_ref()
                .unwrap()
                .downcast_ref::<NativeLvReadPlanError>(),
            Some(
                NativeLvReadPlanError::TraversalLimit { .. }
                    | NativeLvReadPlanError::SpanLimit { .. }
                    | NativeLvReadPlanError::ReadBytesLimit { .. }
            )
        ));
    }
}
