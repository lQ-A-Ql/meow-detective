#[path = "../../structure-runtime/tests/support/analysis_page_visitor.rs"]
mod analysis_page_visitor;
#[path = "../../structure-runtime/tests/support/analysis_page_results.rs"]
mod analysis_pages;
#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;
#[path = "../../structure-runtime/tests/support/structure_layer_fixture.rs"]
mod layers;
#[path = "../../structure-runtime/tests/support/structure_runtime_run.rs"]
mod runs;

use std::sync::{atomic::AtomicBool, Arc};

use base64::Engine as _;
use domain::analysis_query::AnalysisParseStatusDto;
use domain::structure::{ActivityState, StructureGoal, StructureSubmission};
use domain::DataSourceId;
use persistence_sqlite::repositories::{
    LinuxTopologyMembershipRecord, LinuxTopologyMembershipRepo, LinuxTopologyScopeRecord,
    LinuxTopologyScopeRepo, SourceRevisionRepo,
};
use source_reconstruction::cluster_service::{self, TopologyMemberRole, TopologyScopeKind};
use structure_runtime::structure_runtime as runtime;
use structure_runtime::structure_runtime::{
    analysis_source_seeds, register_layer_analysis, run, source_scope_id, ExecutableRegistry,
    LayerAnalysisProfile, RuntimeStart,
};

use fixture::Fixture;

const MANIFEST: &[u8] = b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\n  namespace: kube-system\nspec:\n  containers:\n    - name: kube-apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n";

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
    der_tlv(0x30, &der_tlv(0x31, &der_tlv(0x30, &[oid, val].concat())))
}

fn ca_pem(cn: &str) -> String {
    let version = der_tlv(0xa0, &der_tlv(0x02, &[2]));
    let serial = der_tlv(0x02, &[1]);
    let empty = der_tlv(0x30, &[]);
    let name = der_name(cn);
    let bc_oid = der_tlv(0x06, &[0x55, 0x1d, 0x13]);
    let bc_val = der_tlv(0x04, &der_tlv(0x30, &der_tlv(0x01, &[0xff])));
    let exts = der_tlv(
        0xa3,
        &der_tlv(0x30, &der_tlv(0x30, &[bc_oid, bc_val].concat())),
    );
    let tbs = der_tlv(
        0x30,
        &[
            version,
            serial,
            empty.clone(),
            name.clone(),
            empty.clone(),
            name,
            empty.clone(),
            exts,
        ]
        .concat(),
    );
    let cert = der_tlv(0x30, &[tbs, empty, der_tlv(0x03, &[0])].concat());
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        base64::engine::general_purpose::STANDARD.encode(cert)
    )
}

fn wal_frame(prev_crc: u32, record_type: u8, payload: &[u8]) -> (Vec<u8>, u32) {
    let crc = ceph_wire::crc32c::crc32c(prev_crc, payload);
    let mut frame = Vec::new();
    frame.extend_from_slice(&crc.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    frame.extend_from_slice(&[record_type, 0]);
    frame.extend_from_slice(payload);
    frame.resize((frame.len() + 7) & !7, 0);
    (frame, crc)
}

fn register_k8s_scope(fixture: &Fixture, source_id: &str) {
    let scope_id = format!("scope:kubernetes:{source_id}");
    LinuxTopologyScopeRepo::new(&fixture.connection)
        .insert(&LinuxTopologyScopeRecord {
            id: scope_id.clone(),
            case_id: fixture.case_id.0.clone(),
            scope_kind: TopologyScopeKind::Kubernetes.as_str().into(),
            name: "k8s-test".into(),
            identity_state: "candidate".into(),
            identity_fingerprint: None,
            status: "ready".into(),
            evidence_completeness: "complete".into(),
            diagnostics_json: "[]".into(),
        })
        .unwrap();
    LinuxTopologyMembershipRepo::new(&fixture.connection)
        .insert(&LinuxTopologyMembershipRecord {
            scope_id,
            data_source_id: source_id.into(),
            role: TopologyMemberRole::ControlPlane.as_str().into(),
            member_index: Some(0),
            confidence: "candidate".into(),
            provenance_json: "{}".into(),
        })
        .unwrap();
}

#[test]
fn kubernetes_layer_isolates_corrupt_tails_paginates_details_and_reads_exact_revision_summary() {
    let mut fixture = Fixture::new();
    let _unrelated = fixture.source("unrelated", b"outside scope");
    let mut audit_log = String::new();
    for idx in 0..80 {
        audit_log.push_str(&format!(
            "{{\"requestReceivedTimestamp\":\"2026-12-23T00:00:{:02}Z\",\"auditID\":\"evt-{idx}\",\"verb\":\"get\",\"user\":{{\"username\":\"alice\"}},\"objectRef\":{{\"resource\":\"pods\",\"namespace\":\"default\",\"name\":\"pod-{idx:03}\"}},\"responseStatus\":{{\"code\":200}}}}\n",
            idx % 60
        ));
    }
    audit_log.push_str("{corrupt-tail-json-must-not-enter-output\n");

    let (wal_good, crc1) = wal_frame(0, 1, &[0x08, 0x07]);
    let mut wal_bytes = wal_good;
    // Append a corrupt trailing frame whose CRC does not match.
    let bad_crc = crc1 ^ 0xdead_beef;
    wal_bytes.extend_from_slice(&bad_crc.to_le_bytes());
    wal_bytes.extend_from_slice(&2u16.to_le_bytes());
    wal_bytes.extend_from_slice(&[2, 0, 0x08, 0x09, 0, 0, 0, 0, 0, 0]);

    let mut bad_bolt = vec![0u8; 8192];
    bad_bolt[0] = 0x42;

    let kubeconfig = format!(
        "apiVersion: v1\nclusters:\n- name: prod\n  cluster:\n    server: https://10.0.0.10:6443\n    certificate-authority-data: {}\ncurrent-context: prod\n",
        base64::engine::general_purpose::STANDARD.encode(ca_pem("kubernetes-ca"))
    );
    let flags = b"KUBELET_KUBEADM_ARGS=\"--hostname-override=k8s-worker-01\"\n";

    let capture = layers::logical_source_with_platform(
        &fixture,
        "k8s-node",
        &[
            ("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST),
            ("etc/kubernetes/admin.conf", kubeconfig.as_bytes()),
            ("var/lib/kubelet/kubeadm-flags.env", flags),
            ("var/log/kubernetes/audit.log", audit_log.as_bytes()),
            (
                "var/lib/etcd/member/wal/0000000000000000-0000000000000001.wal",
                &wal_bytes,
            ),
            ("var/lib/etcd/member/snap/db", &bad_bolt),
        ],
        Some("linux"),
    );
    register_k8s_scope(&fixture, "k8s-node");

    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    request.resource_policy.page_bytes = 16 * 1024;
    let scope = source_scope_id(&request).unwrap();
    let seeds = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &scope,
        LayerAnalysisProfile::KubernetesMetadata,
        "control-plane",
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let owner = runs::running(&fixture.connection, &request, "k8s-run", "att-1", "own-1");
    let cancel = Arc::new(AtomicBool::new(false));
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].state, ActivityState::Succeeded);

    let results = analysis_pages::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "kubernetes-metadata",
    );
    assert_eq!(results.len(), 1);
    let details = &results[0].output;
    assert_eq!(details["schemaVersion"], 2);
    assert_eq!(details["status"], "partial");
    assert_eq!(details["nodeName"], "k8s-worker-01");
    assert_eq!(details["nodeNameSource"], "kubelet_flag");
    assert!(serde_json::to_vec(details).unwrap().len() <= 16 * 1024);

    let page_manifest: runtime::AnalysisPageManifest =
        serde_json::from_value(details["detailPages"].clone()).unwrap();
    assert!(page_manifest.page_count >= 2);
    let mut visited_text = String::new();
    let mut audit_events = 0usize;
    let mut wal_records = 0usize;
    analysis_page_visitor::visit_analysis_pages(
        fixture.root.path(),
        &capture.source,
        &page_manifest,
        &cancel,
        |value| {
            visited_text.push_str(&serde_json::to_string(&value).unwrap());
            match value["payload"]["kind"].as_str() {
                Some("auditEvents") => {
                    audit_events += value["payload"]["items"].as_array().unwrap().len();
                }
                Some("walRecords") => {
                    for rec in value["payload"]["items"].as_array().unwrap() {
                        assert_eq!(rec["checksumValid"], true);
                        wal_records += 1;
                    }
                }
                _ => {}
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(audit_events, 80);
    assert_eq!(wal_records, 1);
    assert!(!visited_text.contains("corrupt-tail-json-must-not-enter-output"));
    assert_eq!(
        std::fs::read_dir(fixture.root.path().join("derived/parser-inputs/bolt"))
            .unwrap()
            .count(),
        0
    );

    let summary = cluster_service::get_source_kubernetes_cluster_summary(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &DataSourceId("k8s-node".into()),
    )
    .unwrap();
    assert_eq!(summary.status, AnalysisParseStatusDto::Partial);
    assert_eq!(summary.nodes.len(), 1);
    let node = &summary.nodes[0];
    assert_eq!(node.node_name.as_deref(), Some("k8s-worker-01"));
    assert_eq!(node.parsed_artifact_count, 5);
    assert_eq!(node.failed_artifact_count, 1);
    assert_eq!(node.status, AnalysisParseStatusDto::Partial);

    // Advance source to revision 2 without re-running analysis: query must NOT serve revision 1.
    let next_content = domain::structure::SourceRevisionContent::observed(
        domain::structure::AcquisitionId::new("capture:k8s-node-v2").unwrap(),
        128,
        Some("b".repeat(64)),
    );
    SourceRevisionRepo::new(&fixture.connection)
        .bind(&fixture.case_id.0, "k8s-node", &next_content, true)
        .unwrap();
    let stale_summary = cluster_service::get_source_kubernetes_cluster_summary(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &DataSourceId("k8s-node".into()),
    )
    .unwrap();
    assert_eq!(stale_summary.status, AnalysisParseStatusDto::CandidateFound);
    assert_eq!(stale_summary.nodes[0].parsed_artifact_count, 0);
    assert!(stale_summary.nodes[0].node_name.is_none());
}

#[test]
fn kubernetes_layer_propagates_cancellation_instead_of_swallowing_it() {
    let mut fixture = Fixture::new();
    let capture = layers::logical_source(
        &fixture,
        "k8s-cancel",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let scope = source_scope_id(&request).unwrap();
    let seeds = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &scope,
        LayerAnalysisProfile::KubernetesMetadata,
        "control-plane",
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let owner = runs::running(&fixture.connection, &request, "k8s-c-run", "att-c", "own-c");
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(true)),
        },
        seeds,
        vec![],
    )
    .unwrap();
    assert!(report.analysis_results.is_empty());
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state != ActivityState::Succeeded));
}
