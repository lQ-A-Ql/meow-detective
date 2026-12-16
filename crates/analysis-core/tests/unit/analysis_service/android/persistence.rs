use super::*;
crate::native_source_test_support!();

#[test]
fn android_output_rejects_a_different_source_writer() {
    let fixture = test_support::NativeSourceFixture::new("source", "case");
    let result = persist_android_analysis(
        &fixture.connection,
        &DataSourceId("different-source".into()),
        &[],
        &[],
        &AtomicBool::new(false),
    );
    assert!(matches!(result, Err(AnalysisServiceError::InvalidInput(_))));
}

#[test]
fn cancelled_android_output_returns_before_opening_storage() {
    let fixture = test_support::NativeSourceFixture::new("source", "case");
    let result = persist_android_analysis(
        &fixture.connection,
        &DataSourceId("source".into()),
        &[],
        &[],
        &AtomicBool::new(true),
    );
    assert!(matches!(result, Err(AnalysisServiceError::Cancelled)));
}
