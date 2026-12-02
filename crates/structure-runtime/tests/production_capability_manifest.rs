use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::{Component, Path, PathBuf},
};

use domain::structure::CapabilityKind;
use serde::Deserialize;

#[path = "support/production_capability_manifest_required.rs"]
mod required;

#[path = "support/production_capability_manifest_registry.rs"]
mod registry;

const MANIFEST: &str = "testdata/governance/structure-runtime-production-capabilities.json";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema_version: u32,
    baseline: Baseline,
    entrypoints: Vec<Entrypoint>,
    tests: Vec<TestTarget>,
    fixtures: Vec<Fixture>,
    capabilities: Vec<Capability>,
    production_registry: registry::ProductionRegistry,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    commit: String,
    review_date: String,
    method: String,
    execution_status: String,
    documents: Vec<String>,
    process_plan_reference: String,
    limits: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodeRef {
    path: String,
    anchor: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entrypoint {
    id: String,
    trigger: String,
    code: Vec<CodeRef>,
    boundaries: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestTarget {
    id: String,
    package: String,
    target: String,
    filter: String,
    code: CodeRef,
    ignored: bool,
    environment: Vec<String>,
    limits: Vec<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum FixtureStatus {
    Committed,
    Generated,
    PrivateEnv,
    Missing,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum OracleKind {
    ExternalTool,
    AuthoredBytes,
    ExpectedContract,
    Missing,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    id: String,
    status: FixtureStatus,
    paths: Vec<String>,
    oracle_kind: OracleKind,
    oracle_paths: Vec<String>,
    test_ids: Vec<String>,
    environment: Vec<String>,
    limits: Vec<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
enum Group {
    Source,
    Storage,
    Analysis,
    Downstream,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProductionState {
    Automatic,
    Explicit,
    Service,
    Library,
    Unsupported,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Capability {
    id: String,
    group: Group,
    production_state: ProductionState,
    producer_ids: Vec<String>,
    entrypoint_ids: Vec<String>,
    format: String,
    features: Vec<String>,
    fields: Vec<String>,
    boundaries: Vec<String>,
    retained_code: Vec<CodeRef>,
    planned_capabilities: Vec<CapabilityKind>,
    test_ids: Vec<String>,
    fixture_ids: Vec<String>,
    gaps: Vec<String>,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn load() -> Manifest {
    let file = File::open(root().join(MANIFEST)).expect("read committed capability manifest");
    serde_json::from_reader(file).expect("strict capability manifest schema")
}

fn text(value: &str) {
    assert!(!value.trim().is_empty(), "empty required text");
    assert_eq!(value, value.trim(), "untrimmed text: {value:?}");
}

fn strings(values: &[String], required: bool) {
    assert!(!required || !values.is_empty(), "missing required list");
    let mut seen = BTreeSet::new();
    for value in values {
        text(value);
        assert!(seen.insert(value), "duplicate list item: {value}");
    }
}

fn file(root: &Path, relative: &str) -> PathBuf {
    text(relative);
    assert!(
        !relative.contains('\\'),
        "use repository-relative slash paths"
    );
    let path = Path::new(relative);
    assert!(
        path.components()
            .all(|part| matches!(part, Component::Normal(_))),
        "invalid repository-relative path: {relative}"
    );
    let full = root.join(path).canonicalize().unwrap_or_else(|error| {
        panic!("missing referenced file {relative}: {error}");
    });
    assert!(
        full.starts_with(root),
        "reference leaves repository: {relative}"
    );
    assert!(full.is_file(), "reference must name a file: {relative}");
    full
}

fn code(root: &Path, reference: &CodeRef) {
    assert!(
        reference.path.ends_with(".rs"),
        "code reference must be Rust"
    );
    text(&reference.anchor);
    assert!(
        reference.anchor.len() >= 8,
        "anchor must identify a concrete symbol: {}",
        reference.path
    );
    let contents = std::fs::read_to_string(file(root, &reference.path)).expect("read reference");
    // Anchors are literal evidence pointers; this test does not parse Rust.
    assert!(
        contents.contains(&reference.anchor),
        "missing literal anchor {:?} in {}",
        reference.anchor,
        reference.path
    );
}

fn ids<'a>(values: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    for value in values {
        text(value);
        assert!(
            value.bytes().all(|byte| byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'-' | b'.')),
            "invalid stable ID: {value}"
        );
        assert!(seen.insert(value), "duplicate ID: {value}");
    }
    seen
}

fn references(values: &[String], known: &BTreeSet<&str>, required: bool) {
    strings(values, required);
    for value in values {
        assert!(known.contains(value.as_str()), "unknown reference: {value}");
    }
}

#[test]
fn manifest_has_strict_schema_unique_ids_and_explicit_support_boundaries() {
    let manifest = load();
    assert_eq!(manifest.schema_version, 2);
    assert_eq!(manifest.baseline.method, "static_source_review");
    assert_eq!(manifest.baseline.execution_status, "not_run");
    assert_eq!(manifest.baseline.commit.len(), 40);
    assert!(manifest
        .baseline
        .commit
        .bytes()
        .all(|value| value.is_ascii_hexdigit()));
    chrono::NaiveDate::parse_from_str(&manifest.baseline.review_date, "%Y-%m-%d")
        .expect("review date");
    strings(&manifest.baseline.limits, true);
    strings(&manifest.baseline.documents, true);
    text(&manifest.baseline.process_plan_reference);
    let root = root();
    for document in &manifest.baseline.documents {
        file(&root, document);
    }
    let entries = ids(manifest.entrypoints.iter().map(|value| value.id.as_str()));
    let tests = ids(manifest.tests.iter().map(|value| value.id.as_str()));
    let fixtures = ids(manifest.fixtures.iter().map(|value| value.id.as_str()));
    let capabilities = ids(manifest.capabilities.iter().map(|value| value.id.as_str()));
    assert_eq!(
        ids(entries
            .iter()
            .chain(&tests)
            .chain(&fixtures)
            .chain(&capabilities)
            .copied())
        .len(),
        entries.len() + tests.len() + fixtures.len() + capabilities.len()
    );
    for capability in &manifest.capabilities {
        text(&capability.format);
        strings(&capability.producer_ids, true);
        strings(&capability.features, true);
        strings(&capability.fields, true);
        strings(&capability.boundaries, true);
        strings(&capability.gaps, false);
        references(&capability.entrypoint_ids, &entries, true);
        references(&capability.test_ids, &tests, false);
        references(&capability.fixture_ids, &fixtures, true);
        assert!(!capability.retained_code.is_empty(), "{}", capability.id);
        assert!(
            !capability.planned_capabilities.is_empty(),
            "{}",
            capability.id
        );
        let kinds: BTreeSet<_> = capability.planned_capabilities.iter().collect();
        assert_eq!(kinds.len(), capability.planned_capabilities.len());
        if matches!(
            capability.production_state,
            ProductionState::Library | ProductionState::Unsupported
        ) || capability.test_ids.is_empty()
        {
            assert!(
                !capability.gaps.is_empty(),
                "missing gap: {}",
                capability.id
            );
        }
    }
}

#[test]
fn manifest_code_and_precise_cargo_targets_exist_in_the_owning_packages() {
    let manifest = load();
    let root = root();
    for entry in &manifest.entrypoints {
        text(&entry.trigger);
        strings(&entry.boundaries, true);
        assert!(!entry.code.is_empty());
        for reference in &entry.code {
            code(&root, reference);
        }
    }
    for capability in &manifest.capabilities {
        for reference in &capability.retained_code {
            code(&root, reference);
        }
    }
    for target in &manifest.tests {
        code(&root, &target.code);
        text(&target.package);
        text(&target.target);
        text(&target.filter);
        strings(&target.environment, false);
        strings(&target.limits, true);
        assert!(target.code.anchor.starts_with("fn "), "{}", target.id);
        assert!(target.code.anchor.contains(&target.filter), "{}", target.id);
        let (package_root, _) = target
            .code
            .path
            .split_once("/tests/")
            .expect("physical tests");
        file(&root, &format!("{package_root}/Cargo.toml"));
        let entry = if target.target == "lib" {
            format!("{package_root}/src/lib.rs")
        } else {
            format!("{package_root}/tests/{}.rs", target.target)
        };
        file(&root, &entry);
        let expected_package = if package_root == "apps/desktop/src-tauri" {
            "forensics-desktop"
        } else {
            package_root
                .strip_prefix("crates/")
                .expect("workspace package")
        };
        assert_eq!(target.package, expected_package, "{}", target.id);
        assert!(
            target
                .environment
                .iter()
                .all(|name| name.starts_with("FORENSICS_")),
            "{}",
            target.id
        );
        assert!(
            !target.ignored || !target.environment.is_empty(),
            "{}",
            target.id
        );
    }
}

#[test]
fn fixture_availability_and_oracle_independence_are_not_silently_promoted() {
    let manifest = load();
    let root = root();
    let tests = ids(manifest.tests.iter().map(|value| value.id.as_str()));
    let fixtures: BTreeMap<_, _> = manifest
        .fixtures
        .iter()
        .map(|value| (value.id.as_str(), value))
        .collect();
    for fixture in &manifest.fixtures {
        strings(&fixture.paths, false);
        strings(&fixture.oracle_paths, false);
        strings(&fixture.limits, true);
        strings(&fixture.environment, false);
        references(&fixture.test_ids, &tests, false);
        for path in fixture.paths.iter().chain(&fixture.oracle_paths) {
            file(&root, path);
        }
        match fixture.status {
            FixtureStatus::Committed | FixtureStatus::Generated => {
                assert!(!fixture.paths.is_empty(), "{}", fixture.id);
                assert!(!fixture.test_ids.is_empty(), "{}", fixture.id);
                assert!(fixture.environment.is_empty(), "{}", fixture.id);
            }
            FixtureStatus::PrivateEnv => {
                assert!(
                    fixture.paths.is_empty(),
                    "private inputs use environment references"
                );
                assert!(!fixture.environment.is_empty(), "{}", fixture.id);
            }
            FixtureStatus::Missing => {
                assert!(
                    fixture.paths.is_empty(),
                    "missing input cannot name a present fixture"
                );
                assert_eq!(fixture.oracle_kind, OracleKind::Missing);
            }
        }
        if fixture.oracle_kind != OracleKind::Missing {
            assert!(!fixture.oracle_paths.is_empty(), "{}", fixture.id);
        }
    }
    for capability in &manifest.capabilities {
        if capability.fixture_ids.iter().any(|id| {
            let fixture = fixtures.get(id.as_str()).expect("fixture reference");
            fixture.status == FixtureStatus::Missing || fixture.oracle_kind == OracleKind::Missing
        }) {
            assert!(
                !capability.gaps.is_empty(),
                "missing oracle gap: {}",
                capability.id
            );
        }
    }
}

#[test]
fn required_input_storage_analysis_and_downstream_families_remain_explicit() {
    let manifest = load();
    let capabilities: BTreeMap<_, _> = manifest
        .capabilities
        .iter()
        .map(|value| (value.id.as_str(), value))
        .collect();
    for (group, required) in required::GROUPS {
        for id in required {
            let capability = capabilities
                .get(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            assert_eq!(capability.group, group, "{id}");
        }
    }
}
