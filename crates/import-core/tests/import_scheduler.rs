use import_core::native_catalog_service::ImportActivity;

#[test]
fn independent_import_activity_has_no_cpu_admission_wait_and_releases_guards() {
    let activity = ImportActivity::default();
    let guards = (0..32).map(|_| activity.begin()).collect::<Vec<_>>();
    assert_eq!(activity.snapshot().active_sources, 32);
    drop(guards);
    assert_eq!(activity.snapshot().active_sources, 0);
    assert_eq!(activity.snapshot().peak_active_sources, 32);
}
