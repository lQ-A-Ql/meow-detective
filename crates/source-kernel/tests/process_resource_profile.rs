use source_kernel::resources::{
    configure_process_profile, configured_process_resource_policy, global_pool,
    process_resource_policy, validate_process_profile, ProfileError, ResourceProfile, MIB,
};

#[test]
fn process_profile_is_captured_once_before_root_and_cannot_switch_after_idle() {
    assert!(configured_process_resource_policy().is_none());
    validate_process_profile(ResourceProfile::Standard).unwrap();
    assert!(configured_process_resource_policy().is_none());
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| configure_process_profile(ResourceProfile::Standard).unwrap())
        })
        .collect();
    for thread in threads {
        let policy = thread.join().unwrap();
        assert_eq!(policy, process_resource_policy());
        assert_eq!(policy.root_bytes, 1536 * MIB);
        assert_eq!(policy.resident_target_bytes, 2048 * MIB);
    }
    let root = global_pool();
    assert_eq!(root.snapshot().0.bytes, 0);
    assert!(root.limits().bytes <= 1536 * MIB);
    assert!(matches!(
        configure_process_profile(ResourceProfile::Workstation),
        Err(ProfileError::AlreadyConfigured { .. })
    ));
    assert_eq!(
        configured_process_resource_policy().unwrap().profile,
        ResourceProfile::Standard
    );
}
