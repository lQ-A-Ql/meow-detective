use super::*;

#[test]
fn workstation_requires_30_gib_of_system_visible_memory() {
    let minimum = 30 * 1024 * MIB;
    assert!(!meets_workstation_memory_minimum(None));
    assert!(!meets_workstation_memory_minimum(Some(minimum - 1)));
    assert!(meets_workstation_memory_minimum(Some(minimum)));
    assert!(meets_workstation_memory_minimum(Some(31 * 1024 * MIB)));
}

#[test]
fn profiles_are_explicit_single_capture_and_default_compatible() {
    let mut selection = ProfileSelection::default();
    let standard = selection.select(ResourceProfile::Standard, false).unwrap();
    assert_eq!(standard.root_bytes, 1536 * MIB);
    assert_eq!(standard.resident_target_bytes, 2048 * MIB);
    assert_eq!(
        selection.select(ResourceProfile::Standard, false).unwrap(),
        standard
    );
    assert!(matches!(
        selection.select(ResourceProfile::Workstation, true),
        Err(ProfileError::AlreadyConfigured { .. })
    ));
    assert_eq!(
        serde_json::to_string(&ResourceProfile::Standard).unwrap(),
        "\"standard\""
    );
    assert_eq!(
        serde_json::from_str::<ResourceProfile>("\"workstation\"").unwrap(),
        ResourceProfile::Workstation
    );
    assert!(serde_json::from_str::<ResourceProfile>("\"unknown\"").is_err());
}

#[test]
fn workstation_requires_host_support_and_failed_validation_does_not_capture() {
    let mut selection = ProfileSelection::default();
    assert!(matches!(
        selection.select(ResourceProfile::Workstation, false),
        Err(ProfileError::UnsupportedHost)
    ));
    let policy = selection
        .select(ResourceProfile::Workstation, true)
        .unwrap();
    assert_eq!(policy.profile.as_str(), "workstation");
    assert_eq!(policy.root_bytes, 6144 * MIB);
    assert_eq!(policy.resident_target_bytes, 6144 * MIB);
}

#[test]
fn competing_profile_initializers_capture_exactly_one_policy() {
    let selection = std::sync::Arc::new(Mutex::new(ProfileSelection::default()));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = [ResourceProfile::Standard, ResourceProfile::Workstation]
        .into_iter()
        .map(|profile| {
            let selection = selection.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                selection.lock().unwrap().select(profile, true)
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Err(ProfileError::AlreadyConfigured { .. })))
            .count(),
        1
    );
}

#[test]
fn source_kernel_profile_default_capture_prevents_a_later_live_switch() {
    assert_eq!(ResourceProfile::default(), ResourceProfile::Standard);
    assert_eq!(ResourceProfile::Standard.as_str(), "standard");
    let mut selection = ProfileSelection::default();
    selection.select(ResourceProfile::Standard, true).unwrap();
    assert!(matches!(
        selection.select(ResourceProfile::Workstation, true),
        Err(ProfileError::AlreadyConfigured {
            active: ResourceProfile::Standard,
            requested: ResourceProfile::Workstation
        })
    ));
}
