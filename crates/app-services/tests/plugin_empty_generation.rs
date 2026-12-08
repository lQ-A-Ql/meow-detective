#![cfg(windows)]

mod plugin_fixture_util;
#[path = "support/plugin_runtime.rs"]
mod plugin_runtime;

use std::{collections::BTreeSet, time::Duration};

use artifacts_core::ArtifactExtractor;

use plugin_runtime::PluginCase;

fn generations(fixture: &PluginCase) -> BTreeSet<String> {
    std::fs::read_dir(persistence_source::control::paths::source_dir(
        &fixture.active.case_root,
        &fixture.source_id(),
    ))
    .unwrap()
    .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
    .filter(|name| name.starts_with("source.fjall"))
    .collect()
}

#[test]
fn loaded_plugin_without_candidates_reuses_confirmed_generation_for_the_new_receipt() {
    let mut fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let first = fixture.start("before-unmatched-plugin");
    fixture.wait(&first);
    let (baseline, before) = fixture.confirmed();
    let plugins = plugin_fixture_util::stage_plugins(&["action"]);
    let report = analysis_plugins::plugin_loader::load_plugins_from_dirs_reporting(&[plugins
        .path()
        .to_owned()]);
    assert_eq!(report.plugins.len(), 1);
    assert!(report.rejections.is_empty());
    assert_eq!(report.plugins[0].id(), "meow.fixture.action");
    assert!(!report.plugins[0].supports_path(fixture.evidence.to_str().unwrap()));
    fixture.capabilities = fixture.capabilities.with_plugins(report);
    persistence_source::publication::drain_analysis_generation_gc(Duration::from_secs(10)).unwrap();
    let before_generations = generations(&fixture);
    let next = fixture.start("unmatched-action-plugin");
    fixture.wait(&next);
    assert_eq!(generations(&fixture), before_generations);
    let (stored, result) = fixture.confirmed();
    assert_ne!(next.run_id, first.run_id);
    assert_ne!(next.attempt_id, first.attempt_id);
    assert_ne!(stored.receipt.id, baseline.receipt.id);
    assert_eq!(stored.receipt.attempt.attempt_id, next.attempt_id);
    assert_eq!(result.manifest.generation, before.manifest.generation);
    assert_eq!(
        result.manifest.artifact_revision,
        before.manifest.artifact_revision
    );
    assert_eq!(
        result.manifest.timeline_revision,
        before.manifest.timeline_revision
    );
    assert_eq!(result.manifest.baseline.as_ref(), Some(&baseline.reference));
    assert_eq!(result.counts.scanned_inputs, 0);
    assert_eq!(
        result.counts.artifact_records,
        before.counts.artifact_records
    );
    assert_eq!(
        result.counts.timeline_records,
        before.counts.timeline_records
    );
    assert_eq!(result.details["plugins"].as_array().unwrap().len(), 1);
    assert_eq!(
        result.details["plugins"][0]["pluginId"],
        "meow.fixture.action"
    );
}
