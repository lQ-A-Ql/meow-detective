#[test]
fn emulation_media_preserves_source_ownership_in_camel_case() {
    let plan = domain::emulation::EmulationMediaPlan {
        media: vec![domain::emulation::EmulationMedia {
            data_source_id: "source".into(),
            name: "Boot disk".into(),
            kind: "raw".into(),
            source_revision: 2,
            logical_bytes: 1048576,
        }],
        boot_data_source_id: Some("source".into()),
        firmware: "bios".into(),
        blockers: Vec::new(),
    };
    let value = serde_json::to_value(&plan).unwrap();
    assert_eq!(value["bootDataSourceId"], "source");
    assert_eq!(value["media"][0]["sourceRevision"], 2);
    assert_eq!(
        serde_json::from_value::<domain::emulation::EmulationMediaPlan>(value).unwrap(),
        plan
    );
}
