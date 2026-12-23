use super::*;
use crate::structure_runtime::{
    analysis_pages::PageWriter, run_resources::RunResources, target_control::ActivityConsumers,
    ActivityDefinition, ActivityProof,
};
use domain::{
    structure::{
        AcquisitionId, ActivitySubject, NamespaceOrdering, NamespaceQuery, OrderingRequirement,
        ReadPriority, RunKey, RunOwner, SourceCaptureRef, SourceRevisionContent, SourceRevisionRef,
        StructureGoal, StructureRequest, StructureResourcePolicy, StructureStage, TargetSelector,
        VersionSelection, WorkIdentity,
    },
    DataSourceId, FileEntryId,
};
use persistence_sqlite::CaseReadAccess as _;
use source_kernel::source_runtime::VerificationBatch;
use source_reconstruction::cluster_service::{KubernetesArtifactKind, KubernetesMemberArtifact};
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

struct BudgetHarness {
    _root: tempfile::TempDir,
    case_root: std::path::PathBuf,
    conn: persistence_sqlite::CaseWriteSession,
    source: SourceRevisionRef,
    request: StructureRequest,
    owner: RunOwner,
    batch: VerificationBatch,
    input_proofs: BTreeMap<String, Arc<ActivityProof>>,
    consumers: ActivityConsumers,
    resources: RunResources,
    cancel: Arc<AtomicBool>,
    inputs: BTreeSet<String>,
}

impl BudgetHarness {
    fn new(id: &str, page_bytes: u64) -> Self {
        let root = tempfile::tempdir().unwrap();
        let case_root = root.path().to_path_buf();
        let conn = persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db"))
            .unwrap();
        conn.run_migrations().unwrap();
        let case_id = domain::CaseId("case-k8s-budget".into());
        persistence_sqlite::repositories::CaseRepo::new(&conn)
            .create(&domain::CaseMeta {
                id: case_id.clone(),
                name: "budget".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            })
            .unwrap();
        let ds = domain::DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: domain::DataSourceKind::LogicalDirectory,
            source_path: case_root.join(id),
            imported_at: chrono::Utc::now(),
            provenance: domain::DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(id, Some("linux"), None);
        storage.import_state = "ready".into();
        persistence_sqlite::repositories::DataSourceRepo::new(&conn)
            .insert_with_storage(&case_id, &ds, &storage)
            .unwrap();
        let src_conn = persistence_source::control::open_source_db(&case_root, &ds.id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&src_conn)
            .upsert_source_local_metadata(&case_id, &ds)
            .unwrap();
        let store = persistence_source::runtime::open_store_for_write(&src_conn)
            .unwrap()
            .unwrap();
        let digest = "a".repeat(64);
        let acquisition_id = AcquisitionId::new(format!("acq-{id}")).unwrap();
        let source = persistence_sqlite::repositories::SourceRevisionRepo::new(&conn)
            .bind(
                &case_id.0,
                id,
                &SourceRevisionContent::observed(acquisition_id.clone(), 16, Some(digest.clone())),
                true,
            )
            .unwrap();
        persistence_source::store::replace_source_generation(&store, id, "import", &digest)
            .unwrap();
        let key = persistence_source::test_fixtures::encode_key(
            "projection",
            &[persistence_source::test_fixtures::KeyPart::Text(id.into())],
        )
        .unwrap();
        store
            .write_envelope(
                persistence_source::test_fixtures::KeyspaceName::Meta,
                key,
                &persistence_source::test_fixtures::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{id}"),
                    id,
                    1,
                    id.as_bytes().to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        drop(store);
        drop(src_conn);
        let policy = StructureResourcePolicy {
            bytes: source_kernel::resources::GLOBAL_BYTES,
            readers: 2,
            handles: 64,
            cpu: 2,
            io_domains: 2,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 64,
            page_rows: 512,
            page_bytes,
        };
        let resources = RunResources::new(&policy).unwrap();
        let capture = SourceCaptureRef {
            source: source.clone(),
            acquisition_id,
        };
        let request = StructureRequest {
            case_id: case_id.0.clone(),
            source_scope: vec![capture],
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Analyze]),
            analysis_profiles: BTreeSet::from(["kubernetes-metadata".to_string()]),
            resource_policy: policy,
            adapter_hints: BTreeSet::new(),
        };
        let owner = RunOwner {
            key: RunKey {
                case_id: case_id.0,
                run_id: "budget-run".into(),
            },
            attempt_id: "att-1".into(),
            owner_id: "own-1".into(),
        };
        let coverage_context = domain::structure::CoverageContext {
            view_id: "view:budget".into(),
            native_namespace: "kubernetes-metadata".into(),
            version: domain::structure::VersionBoundary {
                adapter_id: "kubernetes-metadata".into(),
                native_kind: "published-generation".into(),
                native_value: digest.clone(),
                witness_sha256: "3".repeat(64),
            },
        };
        let target = TargetSelector::Namespace {
            view_id: coverage_context.view_id.clone(),
            namespace_snapshot: digest,
            root_id: "control-plane".into(),
            query: NamespaceQuery {
                filters: BTreeSet::new(),
                fields: BTreeSet::from(["native-summary".into()]),
                ordering: NamespaceOrdering::Native {
                    ordering_id: "analysis-summary-v1".into(),
                },
                page_size: 1,
                cursor: None,
            },
        };
        let query_sha256 =
            domain::structure::canonical_identity_digest("analysis-result-query-v1", &target)
                .unwrap();
        let selector_sha256 =
            domain::structure::canonical_identity_digest("target-selector-v1", &target).unwrap();
        let inputs = BTreeSet::from([String::from("cap:k8s")]);
        let definition = ActivityDefinition {
            work: WorkIdentity {
                operation_id: "analyze-published-native-state".into(),
                adapter_id: "kubernetes-metadata".into(),
                adapter_version: "kubernetes-metadata-v2".into(),
                goal_id: "kubernetes-metadata".into(),
                input_capability_versions: inputs.clone(),
                selector_sha256,
                version_witness_sha256: "1".repeat(64),
                scope_witness_sha256: "2".repeat(64),
                ordering: OrderingRequirement::Unordered,
                policy_version: "kubernetes-metadata-v2".into(),
            },
            stage: StructureStage::InvestigationAnalysis,
            subject: ActivitySubject::Target { selector: target },
            scope_id: "scope:budget".into(),
            required_capabilities: BTreeSet::from([
                domain::structure::CapabilityKind::ResourceRecords,
            ]),
            requested_coverage: Some(domain::structure::TargetCoverage::Namespace(
                domain::structure::NamespaceCoverage {
                    context: coverage_context,
                    root_id: "control-plane".into(),
                    query_sha256,
                    ordering_id: "analysis-summary-v1".into(),
                    pages: vec![],
                    manifest: None,
                },
            )),
            dependencies: BTreeSet::new(),
            parameters: serde_json::json!({}),
        };
        let consumers = ActivityConsumers::direct(&definition).unwrap();
        let batch = VerificationBatch::new(None).unwrap();
        Self {
            _root: root,
            case_root,
            conn,
            source,
            request,
            owner,
            batch,
            input_proofs: BTreeMap::new(),
            consumers,
            resources,
            cancel: Arc::new(AtomicBool::new(false)),
            inputs,
        }
    }

    fn context(&self) -> ExecutionContext<'_> {
        ExecutionContext {
            connection: self.conn.read(),
            case_root: &self.case_root,
            request: &self.request,
            owner: &self.owner,
            batch: &self.batch,
            input_proofs: &self.input_proofs,
            cancel: &self.cancel,
            resources: &self.resources,
            consumers: &self.consumers,
        }
    }
}

#[test]
fn fit_artifact_summary_truncates_long_and_multibyte_paths_and_rejects_impossible_budget() {
    let harness = BudgetHarness::new("k8s-sum", 4096);
    let _scope = harness.resources.enter();
    let ctx = harness.context();
    let writer = PageWriter::with_inputs(
        &ctx,
        &harness.source,
        "kubernetes-artifact-summaries/1",
        harness.inputs.clone(),
    )
    .unwrap();

    for path in [
        format!("etc/kubernetes/manifests/{}.yaml", "a".repeat(3400)),
        format!("etc/kubernetes/manifests/{}.yaml", "文".repeat(1200)),
    ] {
        let entry = KubernetesMemberArtifact {
            data_source_id: DataSourceId("k8s-sum".into()),
            file_id: FileEntryId("f1".into()),
            path: path.clone(),
            kind: KubernetesArtifactKind::StaticPodManifest,
            size: 128,
            deleted: false,
            encrypted: false,
        };
        let outcome = artifact::ArtifactOutcome {
            status: "parsed",
            value: json!({
                "sourceId": "k8s-sum",
                "fileId": "f1",
                "path": path,
                "kind": "static_pod_manifest",
                "size": 128,
                "deleted": false,
                "encrypted": false,
                "sha256": "b".repeat(64),
                "status": "parsed",
                "summary": "manifests=kube-apiserver",
                "diagnostics": [],
            }),
        };
        let fitted = fit_artifact_summary(&writer, &entry, outcome, 4096).unwrap();
        assert_eq!(fitted.status, "partial");
        assert_eq!(fitted.value["status"], "partial");
        assert_eq!(fitted.value["sourceId"], "k8s-sum");
        assert_eq!(fitted.value["fileId"], "f1");
        assert_eq!(fitted.value["kind"], "static_pod_manifest");
        assert_eq!(fitted.value["sha256"], "b".repeat(64));
        assert_eq!(fitted.value["summaryTruncated"], true);
        assert_eq!(fitted.value["pathTruncated"], true);
        assert!(fitted.value["path"].as_str().unwrap().ends_with("..."));
        assert!(writer.fits_single_record(&fitted.value).unwrap());
    }

    let tiny = BudgetHarness::new("k8s-tiny", 512);
    let _tiny_scope = tiny.resources.enter();
    let tiny_ctx = tiny.context();
    let tiny_writer = PageWriter::with_inputs(
        &tiny_ctx,
        &tiny.source,
        "kubernetes-artifact-summaries/1",
        tiny.inputs.clone(),
    )
    .unwrap();
    let entry = KubernetesMemberArtifact {
        data_source_id: DataSourceId("k8s-tiny".into()),
        file_id: FileEntryId("f1".into()),
        path: "a.yaml".into(),
        kind: KubernetesArtifactKind::StaticPodManifest,
        size: 10,
        deleted: false,
        encrypted: false,
    };
    let outcome = artifact::ArtifactOutcome {
        status: "parsed",
        value: json!({
            "sourceId": "k8s-tiny",
            "fileId": "f1",
            "path": "a.yaml",
            "kind": "static_pod_manifest",
            "size": 10,
            "status": "parsed",
        }),
    };
    assert!(matches!(
        fit_artifact_summary(&tiny_writer, &entry, outcome, 512),
        Err(RuntimeError::Target(
            domain::structure::TargetFailure::ResourceLimit { .. }
        ))
    ));
}

#[test]
fn write_chunked_accounts_for_envelope_overhead_and_keeps_every_writable_item() {
    let harness = BudgetHarness::new("k8s-chunk", 4096);
    let _scope = harness.resources.enter();
    let ctx = harness.context();
    let mut writer = PageWriter::with_inputs(
        &ctx,
        &harness.source,
        "kubernetes-artifact-details/1",
        harness.inputs.clone(),
    )
    .unwrap();
    let entry = KubernetesMemberArtifact {
        data_source_id: DataSourceId("k8s-chunk".into()),
        file_id: FileEntryId("audit-1".into()),
        path: format!("var/log/kubernetes/audit.log.{}", "p".repeat(1600)),
        kind: KubernetesArtifactKind::AuditLog,
        size: 10_000,
        deleted: false,
        encrypted: false,
    };
    let mut items: Vec<Value> = (0..20)
        .map(|i| {
            json!({
                "auditId": format!("ok-{i}"),
                "verb": "get",
                "name": format!("pod-{i:03}"),
                "pad": "x".repeat(140),
            })
        })
        .collect();
    items.push(json!({
        "auditId": "too-big",
        "verb": "get",
        "name": "z".repeat(4000),
    }));
    let (written, skipped) =
        details::write_chunked(&mut writer, &entry, "auditEvents", &items).unwrap();
    assert_eq!(written, 20);
    assert_eq!(skipped, 1);
    let manifest = writer.finish().unwrap();
    assert!(manifest.page_count >= 2);
}
