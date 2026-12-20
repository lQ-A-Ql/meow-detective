//! Bounded-memory oracle for large NTFS benchmarks. Sorting uses SQLite's disk
//! sorter, and only one row is materialized in Rust at a time.
use super::Value;
use persistence_source::SourceReadAccess;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path, sync::Arc};

pub(super) const FINGERPRINT_CONTRACT_VERSION: u32 = 3;
const TABLE_ORACLE_ORDER: &str = "canonical-primary-id; graph-nodes-before-edges";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Fingerprint {
    pub rows: u64,
    pub sha256: String,
}

pub(super) fn capture_import_profile(path: &Path, workers: usize) -> serde_json::Value {
    // The runner fingerprints either one raw file or a complete E01 segment
    // set. Refuse virtual adapters whose backing files are outside that scope.
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("e01"))
    {
        use evidence_core::EvidenceReader;
        let reader = evidence_core::RawImageReader::open(path).unwrap();
        assert_eq!(
            reader.info().kind,
            "raw",
            "benchmark requires bare RAW bytes"
        );
        assert_eq!(reader.backing_paths().len(), 1);
    }
    let mode = match std::env::var("FORENSICS_IMPORT_BENCH_ANALYSIS").as_deref() {
        Err(_) | Ok("metadataOnly") => super::ImportAnalysisMode::MetadataOnly,
        Ok("fullContent") => super::ImportAnalysisMode::FullContent,
        value => panic!("unsupported benchmark analysis mode: {value:?}"),
    };
    super::with_import_context(
        path,
        true,
        workers,
        mode,
        |conn, case_conn, root, case, source, report| {
            let replacements = super::canonical_identity_replacements(conn, case, source);
            let normalizer = configure_graph_identity_map(conn, replacements.clone());
            let catalog =
                fingerprint_canonical_rows(super::native_catalog_snapshot(conn, &replacements));
            let graph = fingerprint_graph(
                conn,
                &[super::queries::NODES, super::queries::EDGES],
                &normalizer,
            );
            let timeline =
                fingerprint_canonical_rows(super::native_timeline_snapshot(conn, &replacements));
            assert!(
                report.partition_aggregates.iter().any(|sample| {
                    sample.phase == super::Phase::MftRead && sample.scanned_records > 0
                }),
                "benchmark requires at least one NTFS MFT scan"
            );
            let mut payload = serde_json::json!({
                "schemaVersion": 2, "oracleVersion": FINGERPRINT_CONTRACT_VERSION,
                "timelinePolicy": super::projection_policy::describe(),
                "oracleOrder": TABLE_ORACLE_ORDER,
                "analysisMode": mode.as_str(), "platform": "windows",
                "executionMode": mode.as_str(),
                "workersRequested": workers,
                "workersResolved": import_core::catalog::resolve_import_worker_count(Some(workers)),
                "catalogRows": catalog.rows, "catalogSha256": catalog.sha256,
                "graphRows": graph.rows, "graphSha256": graph.sha256,
                "timelineRows": timeline.rows, "timelineSha256": timeline.sha256,
                "semanticOracle": super::semantics::capture(conn, case_conn, root, case, source, &normalizer),
                "report": report,
            });
            super::resource_observations::attach(&mut payload);
            payload
        },
    )
}

#[derive(Clone)]
pub(super) struct BenchmarkIdentityMap {
    identities: Arc<HashMap<String, String>>,
    regex: Arc<regex::Regex>,
}

impl BenchmarkIdentityMap {
    pub(super) fn normalize_identity(&self, value: &str) -> String {
        self.regex
            .replace_all(value, |capture: &regex::Captures<'_>| {
                self.identities
                    .get(&capture[0])
                    .cloned()
                    .unwrap_or_else(|| capture[0].to_owned())
            })
            .into_owned()
    }

    pub(super) fn replacements(&self) -> Vec<(String, String)> {
        self.identities
            .iter()
            .map(|(source, normalized)| (source.clone(), normalized.clone()))
            .collect()
    }
}

pub(super) fn identity_map(replacements: Vec<(String, String)>) -> BenchmarkIdentityMap {
    BenchmarkIdentityMap {
        identities: Arc::new(replacements.into_iter().collect()),
        regex: Arc::new(
            regex::Regex::new(r"(?i)[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
                .unwrap(),
        ),
    }
}

pub(super) fn configure_graph_identity_map(
    conn: &(impl SourceReadAccess + ?Sized),
    replacements: Vec<(String, String)>,
) -> BenchmarkIdentityMap {
    let normalizer = identity_map(replacements);
    let function = normalizer.clone();
    persistence_source::test_fixtures::configure_graph_normalizer(conn, move |value| {
        function.normalize_identity(value)
    })
    .unwrap();
    normalizer
}

pub(super) fn fingerprint_graph(
    conn: &(impl SourceReadAccess + ?Sized),
    queries: &[super::GraphQuery],
    normalizer: &BenchmarkIdentityMap,
) -> Fingerprint {
    let (rows, sha256) =
        persistence_source::test_fixtures::graph_fingerprint(conn, queries, |value| {
            normalizer.normalize_identity(value)
        })
        .unwrap();
    Fingerprint { rows, sha256 }
}

/// ID columns have already been canonicalized; evidence cells must remain literal.
pub(super) fn fingerprint_canonical_rows(mut rows: Vec<Vec<Value>>) -> Fingerprint {
    let mut hasher = Sha256::new();
    let mut count = 0;
    rows.sort_by(|left, right| match (left.first(), right.first()) {
        (Some(Value::Text(left)), Some(Value::Text(right))) => left.cmp(right),
        _ => format!("{left:?}").cmp(&format!("{right:?}")),
    });
    for row in rows {
        let values = row
            .into_iter()
            .map(|value| match value {
                Value::Null => serde_json::json!(["null"]),
                Value::Integer(value) => serde_json::json!(["integer", value]),
                Value::Real(value) => serde_json::json!(["real", value]),
                Value::Text(value) => serde_json::json!(["text", value]),
                Value::Blob(value) => serde_json::json!(["blob", hex::encode(value)]),
            })
            .collect::<Vec<_>>();
        hasher.update(serde_json::to_vec(&values).unwrap());
        hasher.update(b"\n");
        count += 1;
    }
    Fingerprint {
        rows: count,
        sha256: hex::encode(hasher.finalize()),
    }
}
