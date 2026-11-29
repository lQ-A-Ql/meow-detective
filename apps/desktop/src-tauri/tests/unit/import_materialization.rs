use super::*;

#[test]
fn registered_layers_follow_declared_dependencies_instead_of_registration_order() {
    let layers = registered_layers();
    assert_eq!(
        layers.iter().map(|layer| layer.id()).collect::<Vec<_>>(),
        ["btrfs", "lvm", "mdraid"]
    );
    let ordered = dependency_order(layers).unwrap();
    assert_eq!(
        ordered.iter().map(|layer| layer.id()).collect::<Vec<_>>(),
        ["mdraid", "lvm", "btrfs"]
    );
}
