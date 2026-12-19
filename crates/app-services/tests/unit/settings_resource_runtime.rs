use super::*;

#[test]
fn unsupported_workstation_activates_standard_once() {
    let mut attempts = Vec::new();
    activate_profile(ResourceProfile::Workstation, |profile| {
        attempts.push(profile);
        match profile {
            ResourceProfile::Workstation => Err(ProfileError::UnsupportedHost),
            ResourceProfile::Standard => Ok(()),
        }
    })
    .unwrap();
    assert_eq!(
        attempts,
        [ResourceProfile::Workstation, ResourceProfile::Standard]
    );
}

#[test]
fn unrelated_activation_errors_do_not_fall_back() {
    let mut attempts = Vec::new();
    let result = activate_profile(ResourceProfile::Workstation, |profile| {
        attempts.push(profile);
        Err(ProfileError::AlreadyConfigured {
            active: ResourceProfile::Standard,
            requested: profile,
        })
    });
    assert!(matches!(
        result,
        Err(ProfileError::AlreadyConfigured { .. })
    ));
    assert_eq!(attempts, [ResourceProfile::Workstation]);
}
