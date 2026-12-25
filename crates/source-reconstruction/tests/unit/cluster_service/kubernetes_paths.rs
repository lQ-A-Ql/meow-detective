use crate::cluster_service::kubernetes_inventory::MemberArtifactCollector;
use crate::cluster_service::kubernetes_paths::{classify_kubernetes_path, KubernetesArtifactKind};
use domain::{DataSourceId, EntryType, FileEntry, FileEntryId};

fn file_entry(id: &str, path: &str) -> FileEntry {
    FileEntry {
        id: FileEntryId(id.to_string()),
        parent_id: None,
        data_source_id: DataSourceId("k8s-paths".to_string()),
        path: path.to_string(),
        name: "entry".to_string(),
        entry_type: EntryType::File,
        size: Some(1),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: true,
        archive: false,
        unix_mode: Some(0o600),
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}

#[test]
fn classifies_control_plane_and_runtime_paths() {
    assert_eq!(
        classify_kubernetes_path("[P2]\\etc\\kubernetes\\manifests\\kube-apiserver.yaml"),
        Some(KubernetesArtifactKind::StaticPodManifest)
    );
    assert_eq!(
        classify_kubernetes_path("/var/lib/etcd/member/snap/db"),
        Some(KubernetesArtifactKind::EtcdBackend)
    );
    assert_eq!(
        classify_kubernetes_path("/var/log/containers/api-abc_default_api-123.log"),
        Some(KubernetesArtifactKind::ContainerLog)
    );
    assert_eq!(
        classify_kubernetes_path("/var/lib/kubelet/pods/uid/volumes/kubernetes.io~secret/token"),
        Some(KubernetesArtifactKind::PodVolume)
    );
}

#[test]
fn preserves_original_path_and_deduplicates_case_and_separator_variants() {
    let mut collector = MemberArtifactCollector::new(DataSourceId("k8s-paths".to_string()));
    for path in [
        "\\etc\\kubernetes\\admin.conf",
        "etc/kubernetes/admin.conf",
        "/etc/kubernetes/admin.conf",
        "/etc/kubernetes/ADMIN.CONF",
        "/etc/kubernetes/not-a-kubernetes-file.txt",
    ] {
        collector.observe(file_entry("same-id", path));
    }
    let inventory = collector.finish();

    assert_eq!(inventory.artifacts.len(), 1);
    assert_eq!(inventory.artifacts[0].path, "/etc/kubernetes/ADMIN.CONF");
    assert!(!inventory.truncated);
}

#[test]
fn applies_a_bounded_inventory_limit() {
    let mut collector = MemberArtifactCollector::new(DataSourceId("k8s-paths".to_string()));
    for index in 0..16_500 {
        collector.observe(file_entry(
            &format!("id-{index}"),
            &format!("/var/log/containers/pod-{index}.log"),
        ));
    }
    let inventory = collector.finish();

    assert_eq!(inventory.artifacts.len(), 16_384);
    assert!(inventory.truncated);
}
