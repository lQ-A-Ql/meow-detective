use super::{identity, Configuration};

#[test]
fn native_node_identity_requires_the_local_member_unique_ids_and_a_single_ca() {
    let mut config = Configuration::default();
    let members = serde_json::json!({
        "cluster": {"name":"pve","version":3},
        "nodename":"alpha",
        "nodelist":{"alpha":{"id":1},"beta":{"id":2}}
    });
    config
        .clusters
        .push(serde_json::from_value(members).unwrap());
    assert!(identity(&config).is_none());
    config.authorities.insert("a".repeat(64));
    let (first, _) = identity(&config).unwrap();
    config.clusters[0].nodename = "beta".into();
    config.clusters[0].cluster.version += 1;
    assert_eq!(identity(&config).unwrap().0, first);
    config.authorities.insert("b".repeat(64));
    assert!(identity(&config).is_none());
    config.authorities.remove(&"a".repeat(64));
    assert_ne!(identity(&config).unwrap().0, first);
    config.clusters[0].nodename = "unlisted".into();
    assert!(identity(&config).is_none());
    config.clusters[0].nodename = "alpha".into();
    config.clusters[0].nodelist.get_mut("alpha").unwrap().id = 2;
    assert!(identity(&config).is_none());
}
