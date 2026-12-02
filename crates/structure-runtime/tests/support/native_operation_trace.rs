use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{atomic::AtomicBool, Mutex},
};

use domain::structure::{
    canonical_identity_digest, ByteRange, ByteRangeSet, NativeReadPlanExpansion, NativeReadPlanRef,
    NativeReadTraceAttempt, NativeReadTraceBinding, NativeReadTraceKind, NativeReadTraceSuccess,
    ReadDemand, ReadIntent, ReadOperation, ReadOperationPlan, ReadPriority, ReadVerification,
    StructureAttemptRef,
};
use evidence_access::structure_access::{
    acquire_registered_scope, plan_registered_access, RegisteredAccessRequest, TargetAccessPlan,
};
use evidence_core::reader::{NativeReadTraceFailure, NativeReadTraceSink};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, storage_object_repo::StorageObjectRepo,
};
use sha2::{Digest, Sha256};

use super::native::NativeDerived;

#[derive(Debug, Clone)]
pub struct ReadFailure {
    pub bytes_read: u64,
    pub kind: io::ErrorKind,
}

#[derive(Debug, Clone)]
pub struct CompletedRead {
    pub attempt: NativeReadTraceAttempt,
    pub result: Result<NativeReadTraceSuccess, ReadFailure>,
}

pub struct TraceObserver {
    pub binding: NativeReadTraceBinding,
    pub plans: Mutex<BTreeMap<String, ReadOperationPlan>>,
    pub expansions: Mutex<Vec<(NativeReadPlanExpansion, String)>>,
    pub events: Mutex<Vec<CompletedRead>>,
    pub remove_on_plan: Mutex<Option<PathBuf>>,
}

impl TraceObserver {
    pub fn new(binding: NativeReadTraceBinding) -> Self {
        binding.validate().unwrap();
        Self {
            binding,
            plans: Mutex::new(BTreeMap::new()),
            expansions: Mutex::new(vec![]),
            events: Mutex::new(vec![]),
            remove_on_plan: Mutex::new(None),
        }
    }

    pub fn events(&self) -> Vec<CompletedRead> {
        self.events.lock().unwrap().clone()
    }
}

impl NativeReadTraceSink for TraceObserver {
    fn binding(&self) -> &NativeReadTraceBinding {
        &self.binding
    }

    fn plan(&self, sha256: &str, plan: &ReadOperationPlan) -> io::Result<()> {
        plan.validate().unwrap();
        assert_eq!(
            sha256,
            canonical_identity_digest("native-executed-read-plan-v1", plan).unwrap()
        );
        let mut plans = self.plans.lock().unwrap();
        assert!(plans.len() < 16);
        if let Some(previous) = plans.insert(sha256.into(), plan.clone()) {
            assert_eq!(previous, *plan);
        }
        if let Some(path) = self.remove_on_plan.lock().unwrap().take() {
            std::fs::rename(&path, path.with_extension("unavailable")).unwrap();
        }
        Ok(())
    }

    fn complete(
        &self,
        attempt: NativeReadTraceAttempt,
        outcome: Result<NativeReadTraceSuccess, NativeReadTraceFailure<'_>>,
    ) -> io::Result<()> {
        attempt.validate().unwrap();
        let result = match outcome {
            Ok(success) => {
                success.validate(&attempt).unwrap();
                Ok(success)
            }
            Err(failure) => {
                assert!(failure.bytes_read <= attempt.range.length());
                Err(ReadFailure {
                    bytes_read: failure.bytes_read,
                    kind: failure.error.kind(),
                })
            }
        };
        let mut events = self.events.lock().unwrap();
        assert!(events.len() < 4096);
        events.push(CompletedRead { attempt, result });
        Ok(())
    }

    fn expanded_plan(
        &self,
        expansion: &NativeReadPlanExpansion,
        sha256: &str,
        plan: &ReadOperationPlan,
    ) -> io::Result<()> {
        assert_eq!(expansion.selected, self.binding.selected_plan);
        self.plan(sha256, plan)?;
        let mut expansions = self.expansions.lock().unwrap();
        assert!(expansions.len() < 16);
        expansions.push((expansion.clone(), sha256.into()));
        Ok(())
    }
}

pub fn access(
    native: &NativeDerived,
    ranges: &[ByteRange],
    cancel: &AtomicBool,
) -> (TargetAccessPlan, NativeReadTraceBinding) {
    let capture = native.capture();
    let scope = acquire_registered_scope(
        &native.case.connection,
        native.case.root.path(),
        &capture.source,
    )
    .unwrap();
    let version = StorageObjectRepo::new(&native.case.connection)
        .version_for_source(&capture.source.case_id, &capture.source.source_id)
        .unwrap()
        .unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner: "native-operation-trace".into(),
    };
    let ranges = ByteRangeSet::new(native.size, ranges.iter().copied()).unwrap();
    let demand = ReadDemand::new(
        capture.source.clone(),
        version.mapping_sha256,
        ReadIntent::ContentRead,
        ranges.clone(),
        ReadPriority::Normal,
        None,
        false,
        vec!["actual-native-read".into()],
        ReadVerification::ContentDigest,
    )
    .unwrap()
    .with_attempt(attempt.clone())
    .unwrap();
    let access = plan_registered_access(
        &native.case.connection,
        native.case.root.path(),
        RegisteredAccessRequest {
            demand,
            file_id: None,
        },
        cancel,
    )
    .unwrap();
    let selected = access.operation_plan().unwrap();
    let binding = NativeReadTraceBinding {
        source_revision: capture.source,
        dependency_revisions: scope.dependencies().to_vec(),
        scope_fingerprint: scope.fingerprint().into(),
        generation_identity: scope.generation_identity().into(),
        target_fingerprint: access.demand().target_fingerprint.clone(),
        ranges,
        attempt,
        selected_plan: NativeReadPlanRef::from_plan(selected).unwrap(),
    };
    (access, binding)
}

pub fn native_bytes(native: &NativeDerived, ranges: &[ByteRange]) -> Vec<u8> {
    let factory = evidence_access::source_runtime::open_factory_with_cancel(
        &native.source.source_path,
        &native.source.kind,
        &AtomicBool::new(false),
    )
    .unwrap();
    let mut reader = factory.open_reader().unwrap();
    let mut bytes = Vec::new();
    for range in ranges {
        reader.seek(SeekFrom::Start(range.start())).unwrap();
        let mut selected = vec![0; range.length() as usize];
        reader.read_exact(&mut selected).unwrap();
        bytes.extend(selected);
    }
    bytes
}

pub fn assert_successes(native: &NativeDerived, observer: &TraceObserver) {
    let events = observer.events();
    assert!(!events.is_empty());
    let plans = observer.plans.lock().unwrap();
    let by_sequence = events
        .iter()
        .map(|event| (event.attempt.sequence, event))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(by_sequence.len(), events.len());
    assert_eq!(
        by_sequence.keys().copied().collect::<Vec<_>>(),
        (0..events.len() as u64).collect::<Vec<_>>()
    );
    for event in &events {
        let success = event.result.as_ref().unwrap();
        success.validate(&event.attempt).unwrap();
        let plan = plans.get(&event.attempt.plan_sha256).unwrap();
        let node = plan
            .operations
            .iter()
            .find(|node| node.id == event.attempt.operation_id)
            .unwrap();
        assert!(node.output_range.start() <= event.attempt.range.start());
        assert!(node.output_range.end() >= event.attempt.range.end());
        if let Some(parent) = event.attempt.parent_sequence {
            let parent = &by_sequence[&parent].attempt;
            assert_eq!(parent.plan_sha256, event.attempt.plan_sha256);
            assert_eq!(parent.kind, NativeReadTraceKind::Operation);
        }
        if let Some(selection) = &success.selection {
            selection.validate(&event.attempt).unwrap();
            let encoded = serde_json::to_vec(selection).unwrap();
            assert_eq!(
                serde_json::from_slice::<domain::structure::NativeReadSelection>(&encoded).unwrap(),
                *selection
            );
            for input in &selection.inputs {
                let child = by_sequence[&input.sequence];
                assert!(child.result.is_ok());
                assert_eq!(child.attempt.parent_sequence, Some(event.attempt.sequence));
                assert_eq!(child.attempt.slot, input.slot);
                assert_eq!(child.attempt.role, input.role);
                assert_eq!(child.attempt.plan_sha256, event.attempt.plan_sha256);
            }
        }
        if let Some(producer) = success.cached_from {
            let producer = by_sequence[&producer];
            assert!(producer.result.is_ok());
            assert_eq!(producer.attempt.operation_id, event.attempt.operation_id);
            assert!(producer.attempt.range.start() <= event.attempt.range.start());
            assert!(producer.attempt.range.end() >= event.attempt.range.end());
        }
        if event.attempt.kind == NativeReadTraceKind::Leaf {
            let ReadOperation::ReadBackingRange { backing, .. } = &node.operation else {
                panic!("actual leaf must be a physical backing operation")
            };
            assert_eq!(event.attempt.backing.as_ref(), Some(backing));
            assert!(native.parents.contains(&backing.capture.source));
            assert_leaf_digest(native, event, success);
        } else {
            assert_eq!(success.bytes_read, 0);
        }
    }
}

fn assert_leaf_digest(
    native: &NativeDerived,
    event: &CompletedRead,
    success: &NativeReadTraceSuccess,
) {
    let backing = event.attempt.backing.as_ref().unwrap();
    let path = DataSourceRepo::new(&native.case.connection)
        .source_path(&domain::DataSourceId(
            backing.capture.source.source_id.clone(),
        ))
        .unwrap();
    let mut file = std::fs::File::open(path).unwrap();
    let mut bytes = vec![0; event.attempt.range.length() as usize];
    file.seek(SeekFrom::Start(event.attempt.range.start()))
        .unwrap();
    file.read_exact(&mut bytes).unwrap();
    assert_eq!(success.bytes_read, bytes.len() as u64);
    assert_eq!(success.output_sha256, hex::encode(Sha256::digest(&bytes)));
}

pub fn observed_sources(observer: &TraceObserver) -> BTreeSet<String> {
    observer
        .events()
        .iter()
        .filter_map(|event| event.attempt.backing.as_ref())
        .map(|backing| backing.capture.source.source_id.clone())
        .collect()
}
