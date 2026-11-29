use super::*;

#[test]
fn extraction_policy_identity_binds_capabilities_and_their_read_policy() {
    let original = LINUX_CAPABILITIES.to_vec();
    let mut changed = original.clone();
    changed[0].read_policy = CandidateReadPolicy::Bounded(1024);
    assert_ne!(policy_identity(original.clone()), policy_identity(changed));
    assert_ne!(
        policy_identity(original.clone()),
        policy_identity(original.into_iter().skip(1))
    );
    assert_eq!(analysis_extraction_policy_identity().len(), 64);
    assert_ne!(
        analysis_extraction_policy_identity(),
        super::super::ANALYSIS_EXTRACTOR_VERSION
    );
}

#[test]
fn plugin_capability_is_selectable_on_both_platforms() {
    let windows = select_capabilities(
        DataSourcePlatform::Windows,
        WINDOWS_CAPABILITIES,
        &[PLUGIN_CAPABILITY_KEY],
    )
    .expect("Windows plugin capability selection");
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].platform, DataSourcePlatform::Windows);

    let linux = select_capabilities(
        DataSourcePlatform::Linux,
        LINUX_CAPABILITIES,
        &[PLUGIN_CAPABILITY_KEY],
    )
    .expect("Linux plugin capability selection");
    assert_eq!(linux.len(), 1);
    assert_eq!(linux[0].platform, DataSourcePlatform::Linux);
}

#[test]
fn default_selection_includes_plugin_capability_key() {
    let windows = select_capabilities(DataSourcePlatform::Windows, WINDOWS_CAPABILITIES, &[])
        .expect("default Windows capabilities");
    assert!(windows
        .iter()
        .any(|capability| capability.key == PLUGIN_CAPABILITY_KEY));
    let linux = select_capabilities(DataSourcePlatform::Linux, LINUX_CAPABILITIES, &[])
        .expect("default Linux capabilities");
    assert!(linux
        .iter()
        .any(|capability| capability.key == PLUGIN_CAPABILITY_KEY));
}

#[test]
fn plugin_capability_drops_out_without_loaded_plugins() {
    let mut selected = select_capabilities(
        DataSourcePlatform::Windows,
        WINDOWS_CAPABILITIES,
        &[PLUGIN_CAPABILITY_KEY],
    )
    .expect("plugin capability selection");
    retain_active_plugin_capability(&mut selected, false);
    assert!(selected.is_empty());

    let mut selected = select_capabilities(
        DataSourcePlatform::Windows,
        WINDOWS_CAPABILITIES,
        &["Registry", PLUGIN_CAPABILITY_KEY],
    )
    .expect("mixed selection");
    retain_active_plugin_capability(&mut selected, false);
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].key, "Registry");

    retain_active_plugin_capability(&mut selected, true);
    assert_eq!(selected.len(), 1, "non-plugin capabilities stay untouched");

    let mut selected = select_capabilities(
        DataSourcePlatform::Windows,
        WINDOWS_CAPABILITIES,
        &[PLUGIN_CAPABILITY_KEY],
    )
    .expect("plugin capability selection");
    retain_active_plugin_capability(&mut selected, true);
    assert_eq!(selected.len(), 1);
}

#[test]
fn unknown_capability_is_still_rejected() {
    let result = select_capabilities(
        DataSourcePlatform::Windows,
        WINDOWS_CAPABILITIES,
        &["NoSuchCapability"],
    );
    assert!(matches!(result, Err(AnalysisServiceError::InvalidInput(_))));
}

#[test]
fn linux_host_artifacts_keep_image_analysis_explicitly_selectable() {
    let host = select_capabilities(
        DataSourcePlatform::Linux,
        LINUX_CAPABILITIES,
        &["LinuxArtifacts"],
    )
    .unwrap();
    assert!(host
        .iter()
        .all(|capability| capability.key != "ImageMetadata"));
    assert!(host
        .iter()
        .any(|capability| capability.key == "LinuxJournal"));
    let explicit = select_capabilities(
        DataSourcePlatform::Linux,
        LINUX_CAPABILITIES,
        &["LinuxArtifacts", "ImageMetadata"],
    )
    .unwrap();
    assert_eq!(
        explicit
            .iter()
            .filter(|capability| capability.key == "ImageMetadata")
            .count(),
        1
    );
}

#[test]
fn bolt_upgrade_invalidates_only_system_config_checkpoints_and_image_outputs() {
    assert_eq!(
        find_capability("LinuxSystemConfig")
            .unwrap()
            .extractor_version(),
        LINUX_SYSTEM_CONFIG_VERSION
    );
    assert_eq!(
        find_capability("LinuxJournal").unwrap().extractor_version(),
        super::super::ANALYSIS_EXTRACTOR_VERSION
    );
    assert_eq!(
        producer_version("linux.docker_image"),
        CONTAINERD_EXTRACTOR_VERSION
    );
    assert_eq!(
        producer_version("linux.passwd"),
        super::super::ANALYSIS_EXTRACTOR_VERSION
    );
    assert_eq!(
        producer_version("registry.system"),
        REGISTRY_EXTRACTOR_VERSION
    );
}
