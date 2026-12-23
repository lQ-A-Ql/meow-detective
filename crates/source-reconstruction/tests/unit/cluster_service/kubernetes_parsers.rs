use crate::cluster_service::{
    parse_etcd_bolt_metadata_from_staged_file, parse_etcd_wal, parse_kubeconfig,
    parse_kubernetes_artifact, parse_kubernetes_audit_log, parse_static_pod_manifests,
    KubernetesArtifactKind, KubernetesAuditIndicator, KubernetesParsedArtifact,
};
use evidence_access::bolt_reader_service::StagedBoltFile;
use evidence_access::datasource_service::{
    detect_image_filesystem, expand_lvm_pool_candidates, ImageFilesystemKind, ImageFilesystemSource,
};
use evidence_core::{EvidenceReader, FileSystemReader};
use image_e01::E01Reader;
use std::io::Read;
use std::path::PathBuf;

#[test]
fn kubeconfig_parser_redacts_credentials_but_keeps_routing_metadata() {
    let input = r#"apiVersion: v1
clusters:
- name: prod
  cluster:
    server: https://api.example.test:6443
    certificate-authority-data: SECRET-CA
contexts:
- name: prod-admin
  context:
    cluster: prod
    user: admin
    namespace: forensic
current-context: prod-admin
users:
- name: admin
  user:
    token: SUPER-SECRET
"#;

    let summary = parse_kubeconfig(input).expect("kubeconfig");

    assert_eq!(summary.current_context.as_deref(), Some("prod-admin"));
    assert_eq!(
        summary.clusters[0].server.as_deref(),
        Some("https://api.example.test:6443")
    );
    assert!(summary.clusters[0].certificate_authority_data_present);
    assert!(summary.users[0].token_present);
    let encoded = serde_json::to_value(&summary).unwrap();
    assert_eq!(encoded["currentContext"], "prod-admin");
    assert_eq!(encoded["users"][0]["tokenPresent"], true);
    assert_eq!(
        encoded["clusters"][0]["certificateAuthorityDataPresent"],
        true
    );
    assert!(!encoded.to_string().contains("SUPER-SECRET"));
    assert!(!encoded.to_string().contains("SECRET-CA"));
}

#[test]
fn static_manifest_parser_extracts_privilege_and_host_path_signals() {
    let input = r#"apiVersion: v1
kind: Pod
metadata:
  name: kube-apiserver
spec:
  hostNetwork: true
  containers:
  - name: kube-apiserver
    image: registry.k8s.io/kube-apiserver:v1.30.0
    command:
    - kube-apiserver
    securityContext:
      privileged: true
  volumes:
  - name: etc
    hostPath:
      path: /etc/kubernetes
"#;

    let summaries = parse_static_pod_manifests(input).expect("manifest");

    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].name.as_deref(), Some("kube-apiserver"));
    assert!(summaries[0].host_network);
    assert_eq!(summaries[0].host_path_count, 1);
    assert_eq!(summaries[0].privileged_container_count, 1);
    let encoded = serde_json::to_value(&summaries[0]).unwrap();
    assert_eq!(encoded["hostPathCount"], 1);
    assert_eq!(encoded["containers"][0]["commandCount"], 1);
}

#[test]
fn audit_parser_flags_security_relevant_events_without_retaining_request_values() {
    let input = concat!(
        r#"{"requestReceivedTimestamp":"2026-09-20T00:00:00Z","verb":"get","user":{"username":"system:anonymous"},"objectRef":{"resource":"secrets","namespace":"default","name":"token"},"sourceIPs":["10.0.0.4"],"responseStatus":{"code":200}}"#,
        "\n",
        r#"{"verb":"create","user":{"username":"alice"},"objectRef":{"resource":"pods","subresource":"exec"},"requestObject":{"spec":{"containers":[{"securityContext":{"privileged":true}}]}}}"#,
    );

    let result = parse_kubernetes_audit_log(input).expect("audit");

    assert_eq!(result.events.len(), 2);
    assert!(result.events[0]
        .indicators
        .contains(&KubernetesAuditIndicator::SecretAccess));
    assert!(result.events[0]
        .indicators
        .contains(&KubernetesAuditIndicator::AnonymousAccess));
    assert!(result.events[1]
        .indicators
        .contains(&KubernetesAuditIndicator::InteractiveExec));
    assert!(result.events[1]
        .indicators
        .contains(&KubernetesAuditIndicator::PrivilegedPod));
}

#[test]
fn etcd_bolt_parser_reads_bucket_geometry_and_redacts_values() {
    let _guard = BOLT_TEST_LOCK.lock().unwrap();
    let image = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../containers-bolt/tests/fixtures/go-bbolt.db"
    ))
    .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut cursor = std::io::Cursor::new(&image);
    let staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut cursor,
        image.len() as u64,
        512 * 1024 * 1024,
        &cancel,
    )
    .unwrap();
    let summary = parse_etcd_bolt_metadata_from_staged_file(&staged, &cancel).expect("Go bbolt");
    assert_eq!(summary.txid, 3);
    assert_eq!(summary.root_page, None);
    assert!(summary.checksum_verified);
    assert_eq!(summary.key_count, 2058);
    let key = summary
        .entries
        .iter()
        .find(|entry| entry.key == "foo")
        .unwrap();
    assert_eq!(key.bucket_path, "key");
    assert_eq!(key.value_length, Some(9));
    assert!(key.value_redacted);
    let encoded = serde_json::to_value(key).unwrap();
    assert_eq!(encoded["valueRedacted"], true);
    assert!(encoded.get("value").is_none());
}

#[test]
fn etcd_wal_parser_validates_frame_and_protobuf_shape() {
    let payload = [0x08u8, 0x07u8];
    let crc = ceph_wire::crc32c::crc32c(0, &payload);
    let mut wal = Vec::new();
    wal.extend_from_slice(&crc.to_le_bytes());
    wal.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    wal.extend_from_slice(&[2, 0]);
    wal.extend_from_slice(&payload);
    wal.resize(16, 0);

    let summary = parse_etcd_wal(&wal).expect("wal");

    assert_eq!(summary.entry_count, 1);
    assert_eq!(summary.checksum_failures, 0);
    assert_eq!(summary.records[0].protobuf_field_count, 1);
    let encoded = serde_json::to_value(&summary).unwrap();
    assert_eq!(encoded["checksumFailures"], 0);
    assert_eq!(encoded["records"][0]["protobufFieldCount"], 1);
}

#[test]
fn parsers_reject_unsafe_yaml_and_corrupt_bolt_input() {
    let _guard = BOLT_TEST_LOCK.lock().unwrap();
    assert!(parse_kubeconfig("a: &anchor value\n").is_err());
    let workspace = tempfile::tempdir().unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let corrupt = [0u8; 8192];
    let mut cursor = std::io::Cursor::new(&corrupt);
    let staged = StagedBoltFile::stage_from_reader(
        workspace.path(),
        &mut cursor,
        corrupt.len() as u64,
        512 * 1024 * 1024,
        &cancel,
    )
    .unwrap();
    assert!(parse_etcd_bolt_metadata_from_staged_file(&staged, &cancel).is_err());
}

static BOLT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn audit_parser_retains_only_structural_response_fields() {
    let input = concat!(
        r#"{"responseObject":{"kind":"Secret","data":{"password":"sensitive-password"}}}"#,
        "\n",
        r#"{"responseObject":{"kind":"Pod","metadata":{"uid":"pod-1","name":"worker"},"spec":{"nodeName":"node-a","containers":[{"env":[{"name":"PASSWORD","value":"sensitive-password"}]}]}}}"#,
    );
    let parsed = parse_kubernetes_audit_log(input).unwrap();
    assert!(parsed.events[0].resource_object.is_none());
    let pod = parsed.events[1].resource_object.as_ref().unwrap();
    assert_eq!(pod["spec"]["nodeName"], "node-a");
    assert!(!pod.to_string().contains("sensitive-password"));
    assert!(pod["spec"]["containers"].is_null());
    let encoded = serde_json::to_value(&parsed).unwrap();
    assert_eq!(
        encoded["events"][1]["resourceObject"]["spec"]["nodeName"],
        "node-a"
    );
    assert!(!encoded.to_string().contains("sensitive-password"));
}

#[test]
fn audit_parser_reports_bounded_invalid_lines_and_wal_tail() {
    let result = parse_kubernetes_audit_log("not-json\n{}\n").expect("audit diagnostics");
    assert_eq!(result.invalid_lines, 1);

    let result = parse_etcd_wal(&[1, 2, 3]).expect("truncated WAL tail is reportable");
    assert!(result.truncated_tail);
    assert!(result.records.is_empty());
}

fn wal_frame(prev_crc: u32, record_type: u8, payload: &[u8], corrupt_crc: bool) -> (Vec<u8>, u32) {
    let crc = ceph_wire::crc32c::crc32c(prev_crc, payload);
    let stored = if corrupt_crc { crc ^ 0x00ff_00ff } else { crc };
    let mut frame = Vec::new();
    frame.extend_from_slice(&stored.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    frame.extend_from_slice(&[record_type, 0]);
    frame.extend_from_slice(payload);
    let aligned = (frame.len() + 7) & !7;
    frame.resize(aligned, 0);
    (frame, crc)
}

#[test]
fn etcd_wal_stops_at_first_checksum_failure_and_keeps_only_verified_prefix() {
    let (f1, crc1) = wal_frame(0, 1, &[0x08, 0x01], false);
    let (f2, crc2) = wal_frame(crc1, 2, &[0x08, 0x02], true);
    let (f3, _) = wal_frame(crc2, 2, &[0x08, 0x03], false);
    let mut wal = Vec::new();
    wal.extend_from_slice(&f1);
    wal.extend_from_slice(&f2);
    wal.extend_from_slice(&f3);

    let summary = parse_etcd_wal(&wal).expect("partial WAL prefix");
    assert_eq!(summary.records.len(), 1);
    assert_eq!(summary.metadata_count, 1);
    assert_eq!(summary.entry_count, 0);
    assert_eq!(summary.checksum_failures, 1);
    assert!(summary.records.iter().all(|r| r.checksum_valid));
}

fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 5);
    out.push(tag);
    if content.len() < 128 {
        out.push(content.len() as u8);
    } else {
        let len_bytes = (content.len() as u32).to_be_bytes();
        let first = len_bytes.iter().position(|&b| b != 0).unwrap();
        let slice = &len_bytes[first..];
        out.push(0x80 | slice.len() as u8);
        out.extend_from_slice(slice);
    }
    out.extend_from_slice(content);
    out
}

fn der_name(cn: &str) -> Vec<u8> {
    let oid = der_tlv(0x06, &[0x55, 0x04, 0x03]);
    let val = der_tlv(0x0c, cn.as_bytes());
    let atv = der_tlv(0x30, &[oid, val].concat());
    let rdn = der_tlv(0x31, &atv);
    der_tlv(0x30, &rdn)
}

fn synthetic_cert_pem(issuer_cn: &str, subject_cn: &str, is_ca: bool) -> String {
    use base64::Engine as _;
    let version = der_tlv(0xa0, &der_tlv(0x02, &[2]));
    let serial = der_tlv(0x02, &[1]);
    let sig_alg = der_tlv(0x30, &[]);
    let issuer = der_name(issuer_cn);
    let validity = der_tlv(0x30, &[]);
    let subject = der_name(subject_cn);
    let spki = der_tlv(0x30, &[]);
    let mut tbs_parts = vec![
        version,
        serial,
        sig_alg.clone(),
        issuer,
        validity,
        subject,
        spki,
    ];
    if is_ca {
        let bc_oid = der_tlv(0x06, &[0x55, 0x1d, 0x13]);
        let bc_val = der_tlv(0x04, &der_tlv(0x30, &der_tlv(0x01, &[0xff])));
        let ext = der_tlv(0x30, &[bc_oid, bc_val].concat());
        let exts = der_tlv(0xa3, &der_tlv(0x30, &ext));
        tbs_parts.push(exts);
    }
    let tbs = der_tlv(0x30, &tbs_parts.concat());
    let cert = der_tlv(0x30, &[tbs, sig_alg, der_tlv(0x03, &[0])].concat());
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        base64::engine::general_purpose::STANDARD.encode(cert)
    )
}

#[test]
fn identity_extraction_distinguishes_subject_from_issuer_and_follows_node_priority() {
    use crate::cluster_service::{
        parse_certificate_metadata, parse_kubelet_flags, resolve_node_identity, NodeIdentityInputs,
    };

    let cert_pem = synthetic_cert_pem("system:node:issuer-decoy", "system:node:worker-cert", false);
    let cert = parse_certificate_metadata(&cert_pem).expect("cert summary");
    assert_eq!(
        cert.subject_common_name.as_deref(),
        Some("system:node:worker-cert")
    );
    assert_eq!(cert.node_name.as_deref(), Some("worker-cert"));
    assert!(!cert.is_ca_hint);

    let ca_pem = synthetic_cert_pem("kubernetes-ca", "kubernetes-ca", true);
    let ca = parse_certificate_metadata(&ca_pem).expect("ca summary");
    assert!(ca.is_ca_hint);
    assert!(ca.node_name.is_none());

    let flags = parse_kubelet_flags(
        "KUBELET_KUBEADM_ARGS=\"--cluster-dns=10.96.0.10 --hostname-override=worker-flag --kubeconfig=/etc/kubernetes/kubelet.conf\"\n",
    );
    assert_eq!(flags.hostname_override.as_deref(), Some("worker-flag"));
    assert_eq!(flags.cluster_dns, vec!["10.96.0.10"]);
    assert_eq!(
        flags.kubeconfig_path.as_deref(),
        Some("/etc/kubernetes/kubelet.conf")
    );

    let resolved = resolve_node_identity(&NodeIdentityInputs {
        kubelet_hostname_overrides: &["worker-flag".into()],
        client_certificate_nodes: &["worker-cert".into()],
        kubeconfig_user_nodes: &["worker-user".into()],
        etcd_node_names: &["worker-etcd".into()],
        audit_node_names: &["worker-audit".into()],
    });
    assert_eq!(resolved.node_name.as_deref(), Some("worker-flag"));
    assert_eq!(resolved.source, Some("kubelet_flag"));
    assert!(resolved.diagnostics.is_empty());

    let resolved = resolve_node_identity(&NodeIdentityInputs {
        client_certificate_nodes: &["worker-cert".into()],
        kubeconfig_user_nodes: &["worker-user".into()],
        etcd_node_names: &["worker-etcd".into()],
        audit_node_names: &["worker-audit".into()],
        ..Default::default()
    });
    assert_eq!(resolved.node_name.as_deref(), Some("worker-cert"));
    assert_eq!(resolved.source, Some("client_certificate"));
    assert!(resolved.diagnostics.is_empty());

    let resolved = resolve_node_identity(&NodeIdentityInputs {
        etcd_node_names: &["worker-etcd".into()],
        audit_node_names: &["worker-audit".into()],
        ..Default::default()
    });
    assert_eq!(resolved.node_name.as_deref(), Some("worker-etcd"));
    assert_eq!(resolved.source, Some("etcd_node_record"));
    assert!(resolved.diagnostics.is_empty());
}

#[test]
fn identity_bundle_prefers_leaf_rejects_universal_string_and_reports_conflicts() {
    use crate::cluster_service::{
        parse_ca_certificate_data_base64, parse_certificate_metadata, resolve_node_identity,
        NodeIdentityInputs,
    };
    use base64::Engine as _;

    let ca_pem = synthetic_cert_pem("kubernetes-ca", "kubernetes-ca", true);
    let leaf_pem = synthetic_cert_pem("kubernetes-ca", "system:node:worker-bundle", false);
    let bundle = format!("{ca_pem}{leaf_pem}");
    let ca_only = parse_certificate_metadata(&ca_pem).expect("ca cert");
    let chosen = parse_certificate_metadata(&bundle).expect("bundle leaf cert");
    assert_eq!(chosen.node_name.as_deref(), Some("worker-bundle"));
    assert!(!chosen.is_ca_hint);
    assert_eq!(
        chosen.bundle_ca_fingerprints,
        vec![ca_only.sha256_fingerprint.clone()]
    );

    let bundle_b64 = base64::engine::general_purpose::STANDARD.encode(bundle.as_bytes());
    let ca_picked = parse_ca_certificate_data_base64(&bundle_b64).expect("ca from bundle");
    assert!(ca_picked.is_ca_hint);
    assert_eq!(ca_picked.sha256_fingerprint, ca_only.sha256_fingerprint);

    // Tag 0x1c is UniversalString (UTF-32BE); must not be misdecoded as UTF-8.
    let version = der_tlv(0xa0, &der_tlv(0x02, &[2]));
    let serial = der_tlv(0x02, &[2]);
    let empty = der_tlv(0x30, &[]);
    let cn_oid = der_tlv(0x06, &[0x55, 0x04, 0x03]);
    let universal_cn = der_tlv(0x1c, b"system:node:bad-utf32");
    let subject = der_tlv(
        0x30,
        &der_tlv(0x31, &der_tlv(0x30, &[cn_oid, universal_cn].concat())),
    );
    let tbs = der_tlv(
        0x30,
        &[
            version,
            serial,
            empty.clone(),
            empty.clone(),
            empty.clone(),
            subject,
            empty.clone(),
        ]
        .concat(),
    );
    let cert = der_tlv(0x30, &[tbs, empty, der_tlv(0x03, &[0])].concat());
    let universal_pem = format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        base64::engine::general_purpose::STANDARD.encode(cert)
    );
    let parsed_universal = parse_certificate_metadata(&universal_pem).expect("universal cert");
    assert!(parsed_universal.subject_common_name.is_none());
    assert!(parsed_universal.node_name.is_none());

    let conflict = resolve_node_identity(&NodeIdentityInputs {
        kubelet_hostname_overrides: &["node-b".into(), "node-a".into()],
        client_certificate_nodes: &["node-a".into()],
        ..Default::default()
    });
    assert!(conflict.node_name.is_none());
    assert!(conflict.source.is_none());
    assert_eq!(
        conflict.diagnostics,
        vec!["node_identity_conflict:kubelet_flag:node-a,node-b"]
    );
}

#[test]
fn dispatch_api_routes_supported_content_parsers_and_skips_metadata_only_kinds() {
    let parsed = parse_kubernetes_artifact(
        KubernetesArtifactKind::Kubeconfig,
        b"apiVersion: v1\ncurrent-context: prod\n",
    )
    .expect("dispatch")
    .expect("kubeconfig result");
    assert!(matches!(parsed, KubernetesParsedArtifact::Kubeconfig(_)));
    assert_eq!(
        parse_kubernetes_artifact(KubernetesArtifactKind::Certificate, b"pem")
            .expect("metadata dispatch"),
        None
    );
}

#[test]
#[ignore = "requires FORENSICS_K8S_CLUSTER_ROOT real Kubernetes E01 cluster sample"]
fn real_kubernetes_sample_reads_and_parses_discovered_control_plane_artifacts() {
    let workspace = tempfile::tempdir().expect("parser workspace");
    let root = std::env::var_os("FORENSICS_K8S_CLUSTER_ROOT")
        .map(PathBuf::from)
        .expect("set FORENSICS_K8S_CLUSTER_ROOT");
    let mut images = std::fs::read_dir(&root)
        .expect("sample root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("E01"))
        })
        .collect::<Vec<_>>();
    images.sort();
    assert!(!images.is_empty(), "sample root must contain E01 members");

    let target_paths = [
        (
            "etc/kubernetes/admin.conf",
            KubernetesArtifactKind::Kubeconfig,
        ),
        (
            "etc/kubernetes/manifests/kube-apiserver.yaml",
            KubernetesArtifactKind::StaticPodManifest,
        ),
        (
            "var/log/kubernetes/audit.log",
            KubernetesArtifactKind::AuditLog,
        ),
        (
            "var/lib/etcd/member/snap/db",
            KubernetesArtifactKind::EtcdBackend,
        ),
    ];
    let mut observed = 0usize;
    let mut parsed = 0usize;
    let mut failures = Vec::new();
    for image in images {
        let mut reader = E01Reader::open(&image).expect("open E01");
        let mut probe = detect_image_filesystem(&mut reader).expect("probe E01");
        expand_lvm_pool_candidates(&mut probe, &image, &domain::DataSourceKind::E01);
        for candidate in probe.candidates.iter().filter(|candidate| {
            matches!(candidate.source, ImageFilesystemSource::LvmLogicalVolume)
                && matches!(
                    candidate.kind,
                    ImageFilesystemKind::Ext4
                        | ImageFilesystemKind::Xfs
                        | ImageFilesystemKind::Btrfs
                )
        }) {
            let Some(identity) = candidate.lvm_identity.as_ref() else {
                continue;
            };
            let reader: Box<dyn EvidenceReader> =
                Box::new(E01Reader::open(&image).expect("reopen E01"));
            let pool = fs_lvm::LvmPool::discover(vec![reader], identity.pv_offsets.clone())
                .expect("discover LVM pool");
            let Some(lv_index) = pool
                .list_volumes()
                .iter()
                .position(|volume| volume.name == identity.lv_name)
            else {
                continue;
            };
            let lv_reader = pool.open_volume(lv_index).expect("open LV");
            let fs: Box<dyn FileSystemReader> = match candidate.kind {
                ImageFilesystemKind::Ext4 => Box::new(
                    fs_ext4::Ext4Reader::open(Box::new(lv_reader), 0).expect("open ext4 LV"),
                ),
                ImageFilesystemKind::Xfs => {
                    Box::new(fs_xfs::XfsReader::open(Box::new(lv_reader), 0).expect("open xfs LV"))
                }
                ImageFilesystemKind::Btrfs => Box::new(
                    fs_btrfs::BtrfsReader::open(Box::new(lv_reader), 0).expect("open btrfs LV"),
                ),
                _ => continue,
            };
            for (path, kind) in target_paths {
                let Ok(mut file) = fs.open_file(path) else {
                    continue;
                };
                observed += 1;
                let mut bytes = Vec::new();
                file.by_ref()
                    .take(512 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .expect("read Kubernetes artifact");
                assert!(
                    bytes.len() <= 512 * 1024 * 1024,
                    "artifact exceeds the production byte limit"
                );
                let outcome = if kind == KubernetesArtifactKind::EtcdBackend {
                    let cancel = std::sync::atomic::AtomicBool::new(false);
                    let mut cursor = std::io::Cursor::new(&bytes);
                    StagedBoltFile::stage_from_reader(
                        workspace.path(),
                        &mut cursor,
                        bytes.len() as u64,
                        512 * 1024 * 1024,
                        &cancel,
                    )
                    .map_err(|error| error.to_string())
                    .and_then(|staged| {
                        parse_etcd_bolt_metadata_from_staged_file(&staged, &cancel)
                            .map(|summary| Some(KubernetesParsedArtifact::EtcdBackend(summary)))
                            .map_err(|error| error.to_string())
                    })
                } else {
                    parse_kubernetes_artifact(kind, &bytes).map_err(|error| error.to_string())
                };
                match outcome {
                    Ok(Some(_)) => parsed += 1,
                    Ok(None) => failures.push(format!("{path}: parser skipped")),
                    Err(error) => failures.push(format!("{path}: {error}")),
                }
                eprintln!(
                    "Kubernetes artifact: image={} lv={} path={} bytes={} kind={kind:?}",
                    image.display(),
                    identity.lv_name,
                    path,
                    bytes.len()
                );
            }
        }
    }
    eprintln!(
        "Kubernetes sample content verification: observed={observed} parsed={parsed} failures={failures:?}"
    );
    assert!(
        observed >= 2,
        "sample should expose control-plane artifacts"
    );
    assert!(
        parsed >= 3,
        "sample should parse kubeconfig, static Pod manifest and etcd backend"
    );
    assert!(
        failures.is_empty(),
        "observed artifacts must parse: {failures:?}"
    );
}

#[test]
#[ignore = "requires FORENSICS_K8S_CLUSTER_ROOT real Kubernetes E01 cluster sample"]
fn real_kubernetes_sample_host_identity_and_cni_paths_are_accounted_for() {
    let root = std::env::var_os("FORENSICS_K8S_CLUSTER_ROOT")
        .map(PathBuf::from)
        .expect("set FORENSICS_K8S_CLUSTER_ROOT");
    let mut images = std::fs::read_dir(root)
        .expect("sample root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("E01"))
        })
        .collect::<Vec<_>>();
    images.sort();
    assert_eq!(
        images.len(),
        4,
        "Kubernetes sample has four evidence members"
    );
    for (index, image) in images.into_iter().enumerate() {
        let mut reader = E01Reader::open(&image).expect("open E01");
        let mut probe = detect_image_filesystem(&mut reader).expect("probe E01");
        expand_lvm_pool_candidates(&mut probe, &image, &domain::DataSourceKind::E01);
        let mut inspected_roots = 0;
        for candidate in probe.candidates.iter().filter(|candidate| {
            matches!(candidate.source, ImageFilesystemSource::LvmLogicalVolume)
                && matches!(
                    candidate.kind,
                    ImageFilesystemKind::Ext4
                        | ImageFilesystemKind::Xfs
                        | ImageFilesystemKind::Btrfs
                )
        }) {
            let Some(identity) = candidate.lvm_identity.as_ref() else {
                continue;
            };
            let reader: Box<dyn EvidenceReader> =
                Box::new(E01Reader::open(&image).expect("reopen E01"));
            let pool = fs_lvm::LvmPool::discover(vec![reader], identity.pv_offsets.clone())
                .expect("LVM pool");
            let Some(lv_index) = pool
                .list_volumes()
                .iter()
                .position(|volume| volume.name == identity.lv_name)
            else {
                continue;
            };
            let lv_reader = pool.open_volume(lv_index).expect("open LV");
            let fs: Box<dyn FileSystemReader> = match candidate.kind {
                ImageFilesystemKind::Ext4 => {
                    Box::new(fs_ext4::Ext4Reader::open(Box::new(lv_reader), 0).expect("ext4"))
                }
                ImageFilesystemKind::Xfs => {
                    Box::new(fs_xfs::XfsReader::open(Box::new(lv_reader), 0).expect("xfs"))
                }
                ImageFilesystemKind::Btrfs => {
                    Box::new(fs_btrfs::BtrfsReader::open(Box::new(lv_reader), 0).expect("btrfs"))
                }
                _ => continue,
            };
            inspected_roots += 1;
            let hostname = fs
                .read_file_range("etc/hostname", 0, 128)
                .expect("hostname");
            let expected = ["master", "node1", "node2", "localhost.localdomain"][index];
            assert_eq!(String::from_utf8_lossy(&hostname).trim(), expected);
            let link = fs
                .read_file_range("etc/os-release", 0, 128)
                .expect("os-release link");
            assert_eq!(
                String::from_utf8_lossy(&link).trim(),
                "../usr/lib/os-release"
            );
            let release = fs
                .read_file_range("usr/lib/os-release", 0, 512)
                .expect("os-release content");
            assert!(String::from_utf8_lossy(&release).contains("VERSION_ID=\"7\""));
            let cni = fs.list_children("etc/cni/net.d");
            if index < 3 {
                assert!(cni
                    .expect("CNI directory")
                    .iter()
                    .any(|entry| entry.name == "10-calico.conflist"));
                let config = fs
                    .read_file_range("etc/cni/net.d/10-calico.conflist", 0, 16 * 1024)
                    .expect("CNI config");
                let summary = crate::cluster_service::parse_cni_config(&config)
                    .expect("parse real CNI config");
                assert!(summary.plugin_types.iter().any(|plugin| plugin == "calico"));
            } else {
                assert!(cni.is_err(), "fourth member has no CNI directory");
            }
            let manifests = fs.list_children("etc/kubernetes/manifests");
            if index == 0 {
                assert!(manifests
                    .expect("control-plane manifests")
                    .iter()
                    .any(|entry| entry.name == "kube-apiserver.yaml"));
                let manifest = fs
                    .read_file_range("etc/kubernetes/manifests/kube-apiserver.yaml", 0, 16 * 1024)
                    .expect("API server manifest");
                let parsed = parse_static_pod_manifests(
                    std::str::from_utf8(&manifest).expect("UTF-8 manifest"),
                )
                .expect("parse API server manifest");
                assert!(parsed
                    .iter()
                    .flat_map(|pod| &pod.containers)
                    .any(|container| {
                        container
                            .image
                            .as_deref()
                            .is_some_and(|image| image.contains("kube-apiserver:"))
                    }));
            } else if index < 3 {
                assert!(manifests.expect("worker manifest directory").is_empty());
            } else {
                assert!(manifests.is_err(), "fourth member has no static manifests");
            }
        }
        assert!(
            inspected_roots > 0,
            "each Kubernetes member must expose a root LV"
        );
    }
}
