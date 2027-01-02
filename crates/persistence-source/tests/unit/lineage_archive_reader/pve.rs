use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc, Mutex},
    time::Instant,
};

use domain::{structure::SourceRevisionRef, CaseId};
use persistence_fjall::instrumentation;
use persistence_sqlite::{
    repositories::{DataSourceRepo, EvidenceLineageRepo},
    CaseReadSession,
};

#[derive(Default)]
struct FieldRecorder(String);

impl tracing::field::Visit for FieldRecorder {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        let _ = write!(self.0, "{}={value:?}", field.name());
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        let _ = write!(self.0, "{}={value}", field.name());
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        let _ = write!(self.0, "{}={value}", field.name());
    }

    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        let _ = write!(self.0, "{}={value}", field.name());
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        let _ = write!(self.0, "{}={value}", field.name());
    }
}

struct PostprocessTraceCollector(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for PostprocessTraceCollector {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target() == "meow_import_postprocess"
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        if event.metadata().target() != "meow_import_postprocess" {
            return;
        }
        let mut fields = FieldRecorder::default();
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

#[test]
#[ignore = "requires a completed six-member PVE import and Ready-source replay"]
fn retained_pve_rbd_replay_proves_file_parents_from_the_verified_prefix() {
    if std::env::var_os("FORENSICS_PVE_RBD_TRACE").is_some() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let subscriber = PostprocessTraceCollector(Arc::clone(&lines));
        tracing::subscriber::with_default(subscriber, run_retained_pve_rbd_replay);
        for line in lines.lock().unwrap().iter() {
            eprintln!("[meow_import_postprocess] {line}");
        }
    } else {
        run_retained_pve_rbd_replay();
    }
}

fn run_retained_pve_rbd_replay() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").unwrap());
    assert!(root.is_absolute());
    let session = CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseId("pve-cluster-import-regression".into());
    let sources = DataSourceRepo::new(&session).find_by_case(&case).unwrap();
    let mut images = sources.iter().filter(|item| item.name == "vm-100-disk-0");
    let image = images.next().unwrap();
    assert!(images.next().is_none());
    let source = SourceRevisionRef {
        case_id: case.0,
        source_id: image.id.0.clone(),
        revision: 1,
    };
    let mut history = EvidenceLineageRepo::new(&session)
        .archives_for_source(
            &source.case_id,
            &source.source_id,
            source.revision,
            u64::MAX,
        )
        .unwrap();
    let target = history.pop().unwrap();
    assert_eq!(target.seal.kind, "native-processing");
    assert_eq!(target.seal.count, 296_382);
    assert_eq!(history.len(), 5);
    assert!(history.iter().all(|entry| entry.sequence < target.sequence));

    let tmp_count_before = count_tmp_files(&root);
    let reader = super::open(&root).unwrap();
    let cancel = AtomicBool::new(false);
    instrumentation::enable();
    instrumentation::reset();
    let started = Instant::now();
    let _lookup = reader
        .prepare_scoped_lookup(&history, &[], &cancel)
        .unwrap();
    let prepared = started.elapsed();
    let tmp_after_prepare = count_tmp_files(&root);
    assert_eq!(
        tmp_after_prepare, tmp_count_before,
        "prepare_scoped_lookup must create zero scratch SQLite files"
    );
    let start = Instant::now();
    let records = reader
        .start_processing_verification(&target.seal, &source.case_id, &history)
        .unwrap()
        .advance(&cancel, None)
        .unwrap()
        .unwrap();
    let verification = start.elapsed();
    let fjall_stats = instrumentation::snapshot();
    instrumentation::disable();
    let records = records.processing.unwrap();
    let mut visited = 0u64;
    let mut by_seq: BTreeMap<u64, u64> = BTreeMap::new();
    records
        .visit_batches(&mut |rows| {
            for record in rows {
                assert_eq!(record.historical_parents, &[true]);
                let outputs = record
                    .historical_outputs
                    .expect("all RBD subjects exist in history");
                for out in outputs {
                    assert!(out.ledger_sequence < target.sequence);
                    *by_seq.entry(out.ledger_sequence).or_default() += 1;
                }
                visited += 1;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(visited, target.seal.count);
    assert_eq!(by_seq.get(&801).copied().unwrap_or(0), target.seal.count);
    assert_eq!(by_seq.get(&1353).copied().unwrap_or(0), target.seal.count);
    assert_eq!(
        by_seq.len(),
        2,
        "outputs must come strictly from 801 and 1353"
    );
    eprintln!(
        "PVE RBD facts={visited} prepare={prepared:?} \
         verification={verification:?} scan_calls={} scan_entries={} \
         point_reads={} bytes_read={} outputs_by_seq={by_seq:?}",
        fjall_stats.scan_calls,
        fjall_stats.scan_entries,
        fjall_stats.point_reads,
        fjall_stats.bytes_read,
    );
}

fn count_tmp_files(root: &std::path::Path) -> usize {
    std::fs::read_dir(root)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"))
        .count()
}
