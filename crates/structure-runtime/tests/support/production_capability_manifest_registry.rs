use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{code, ids, load, references, root, strings, text, CodeRef};

#[path = "production_capability_manifest_ast.rs"]
mod ast;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProductionRegistry {
    source_kinds: Vec<SourceKind>,
    input_kinds: Vec<InputKind>,
    submission_input_kinds: Vec<InputKind>,
    bootstrap_kinds: Vec<SourceKind>,
    producer_owners: Vec<ProducerOwner>,
    parser_registrations: Vec<ParserRegistration>,
    production_factories: Vec<ProductionFactory>,
    runtime_registrations: Vec<RuntimeRegistration>,
    bitlocker_registration: BitLockerRegistration,
    dynamic_plugins: DynamicPlugins,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceKind {
    variant: String,
    entrypoint_ids: Vec<String>,
    capability_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InputKind {
    variant: String,
    entrypoint_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProducerOwner {
    producer_id: String,
    capability_id: Option<String>,
    entrypoint_id: Option<String>,
    code: Option<CodeRef>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParserRegistration {
    id: String,
    code: CodeRef,
    symbol: String,
    members: Vec<RegisteredMember>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisteredMember {
    key: String,
    producer_ids: Vec<String>,
    unavailable_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeRegistration {
    id: String,
    code: CodeRef,
    activation: String,
    descriptors: Vec<String>,
    producer_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProductionFactory {
    code: CodeRef,
    symbols: Vec<String>,
    limits: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BitLockerRegistration {
    code: CodeRef,
    definition: CodeRef,
    descriptors: Vec<String>,
    producer_ids: Vec<String>,
    limits: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DynamicPlugins {
    identity: String,
    uniqueness: String,
    registration: CodeRef,
    production_query: CodeRef,
    producer_id: String,
    inventory_status: String,
    limits: Vec<String>,
}

#[test]
fn every_producer_has_one_canonical_owner_and_every_capability_resolves_to_it() {
    let manifest = load();
    let registry = &manifest.production_registry;
    let entries = ids(manifest.entrypoints.iter().map(|entry| entry.id.as_str()));
    let capabilities: BTreeMap<_, _> = manifest
        .capabilities
        .iter()
        .map(|value| (value.id.as_str(), value))
        .collect();
    let mut owners = BTreeMap::new();
    for owner in &registry.producer_owners {
        text(&owner.producer_id);
        assert!(
            owners.insert(owner.producer_id.as_str(), owner).is_none(),
            "duplicate canonical producer: {}",
            owner.producer_id
        );
        assert!(owner.capability_id.is_some() || owner.entrypoint_id.is_some());
        if let Some(id) = &owner.capability_id {
            assert!(capabilities.contains_key(id.as_str()), "{id}");
        }
        if let Some(id) = &owner.entrypoint_id {
            assert!(entries.contains(id.as_str()), "{id}");
            assert!(
                owner.code.is_some(),
                "registration-only producer needs exact owning code"
            );
        }
        if let Some(reference) = &owner.code {
            code(&root(), reference);
        }
    }
    let known = owners.keys().copied().collect::<BTreeSet<_>>();
    let mut referenced = BTreeSet::new();
    for capability in &manifest.capabilities {
        references(&capability.producer_ids, &known, true);
        referenced.extend(capability.producer_ids.iter().map(String::as_str));
    }
    for registration in &registry.parser_registrations {
        for member in &registration.members {
            references(
                &member.producer_ids,
                &known,
                member.unavailable_reason.is_none(),
            );
            if let Some(reason) = &member.unavailable_reason {
                text(reason);
                assert!(member.producer_ids.is_empty());
            }
            referenced.extend(member.producer_ids.iter().map(String::as_str));
        }
    }
    for registration in &registry.runtime_registrations {
        references(&registration.producer_ids, &known, true);
        referenced.extend(registration.producer_ids.iter().map(String::as_str));
    }
    references(&registry.bitlocker_registration.producer_ids, &known, true);
    referenced.extend(
        registry
            .bitlocker_registration
            .producer_ids
            .iter()
            .map(String::as_str),
    );
    assert_eq!(referenced, known, "orphan or missing producer definition");
}

#[test]
fn every_production_source_input_and_bootstrap_variant_has_an_exact_manifest_mapping() {
    let manifest = load();
    let registry = &manifest.production_registry;
    let entries = ids(manifest.entrypoints.iter().map(|entry| entry.id.as_str()));
    let capabilities = ids(manifest.capabilities.iter().map(|value| value.id.as_str()));
    let mut sources = BTreeSet::new();
    for source in &registry.source_kinds {
        assert!(
            sources.insert(source.variant.clone()),
            "duplicate source variant"
        );
        references(&source.entrypoint_ids, &entries, true);
        references(&source.capability_ids, &capabilities, true);
    }
    assert_eq!(
        sources,
        ast::enum_variants(
            &ast::read(&root(), "crates/domain/src/datasource/mod.rs"),
            "DataSourceKind",
        )
    );
    let mut inputs = BTreeSet::new();
    for input in &registry.input_kinds {
        assert!(
            inputs.insert(input.variant.clone()),
            "duplicate input variant"
        );
        references(&input.entrypoint_ids, &entries, true);
    }
    let input_variants = ast::enum_variants(
        &ast::read(&root(), "crates/app-services/src/import/request.rs"),
        "ImportSourceKind",
    );
    assert_eq!(inputs, input_variants);
    let mut wire_variants = ast::enum_variants(
        &ast::read(&root(), "crates/transport/src/proto/meow/imports/v1.rs"),
        "SourceKind",
    );
    assert!(wire_variants.remove("Unspecified"));
    assert_eq!(input_variants, wire_variants);
    assert_eq!(
        input_variants,
        ast::match_keys(
            &ast::read(
                &root(),
                "apps/desktop/src-tauri/src/commands/import/schedule/preparation.rs",
            ),
            "import_request",
        ),
    );
    let mut submission_inputs = BTreeSet::new();
    for input in &registry.submission_input_kinds {
        assert!(
            submission_inputs.insert(input.variant.clone()),
            "duplicate submitted input variant"
        );
        references(&input.entrypoint_ids, &entries, true);
    }
    assert_eq!(
        submission_inputs,
        ast::enum_variants(
            &ast::read(&root(), "crates/domain/src/structure/submission/input.rs"),
            "StructureInputRef",
        )
    );
    let mut bootstraps = BTreeSet::new();
    for source in &registry.bootstrap_kinds {
        assert!(
            bootstraps.insert(source.variant.clone()),
            "duplicate bootstrap variant"
        );
        references(&source.entrypoint_ids, &entries, true);
        references(&source.capability_ids, &capabilities, true);
    }
    assert_eq!(
        bootstraps,
        ast::enum_variants(
            &ast::read(&root(), "crates/domain/src/structure/bootstrap.rs"),
            "StructureBootstrapSourceKind",
        )
    );
}

#[test]
fn actual_native_parser_registration_sets_match_the_manifest_in_both_directions() {
    let manifest = load();
    let registry = &manifest.production_registry;
    let parser_sets = ids(registry
        .parser_registrations
        .iter()
        .map(|value| value.id.as_str()));
    assert_eq!(
        parser_sets,
        BTreeSet::from([
            "registry.windows-capabilities",
            "registry.linux-capabilities",
            "registry.android-capabilities",
            "registry.windows-native-extractors",
            "registry.linux-routes",
            "registry.filesystem-kinds",
            "registry.image-readers",
            "registry.filesystem-readers",
            "registry.kubernetes-dispatch",
        ])
    );
    for registration in &registry.parser_registrations {
        code(&root(), &registration.code);
        let file = ast::read(&root(), &registration.code.path);
        let actual = match registration.id.as_str() {
            "registry.windows-capabilities"
            | "registry.linux-capabilities"
            | "registry.android-capabilities" => ast::capability_keys(&file, &registration.symbol),
            "registry.windows-native-extractors" => ast::native_extractor_keys(&file),
            "registry.linux-routes" | "registry.filesystem-kinds" => {
                ast::enum_variants(&file, &registration.symbol)
            }
            "registry.filesystem-readers" => ast::reader_constructors(&file),
            "registry.image-readers" | "registry.kubernetes-dispatch" => {
                ast::match_keys(&file, &registration.symbol)
            }
            other => panic!("unreviewed registry {other}"),
        };
        let mut recorded = BTreeSet::new();
        for member in &registration.members {
            text(&member.key);
            assert!(
                recorded.insert(member.key.clone()),
                "duplicate registration key"
            );
            if registration.id == "registry.windows-native-extractors" {
                let (category, extractor) = member.key.split_once('/').expect("native factory");
                assert_eq!(member.producer_ids.len(), 1);
                let producer = &member.producer_ids[0];
                let owner = registry
                    .producer_owners
                    .iter()
                    .find(|owner| owner.producer_id == *producer)
                    .expect("canonical native owner");
                let capability = manifest
                    .capabilities
                    .iter()
                    .find(|capability| Some(&capability.id) == owner.capability_id.as_ref())
                    .expect("native capability");
                let implementation = &capability.retained_code[0];
                let actual_id =
                    ast::extractor_identity(&ast::read(&root(), &implementation.path), extractor);
                let prefixes = ast::native_prefixes(&ast::read(
                    &root(),
                    "crates/analysis-core/src/analysis_service/capability.rs",
                ));
                assert_eq!(*producer, format!("{}{actual_id}", prefixes[category]));
            }
        }
        assert_eq!(actual, recorded, "registration set {}", registration.id);
    }
    assert_eq!(
        registry
            .parser_registrations
            .iter()
            .flat_map(|registration| &registration.members)
            .flat_map(|member| &member.producer_ids)
            .filter(|producer| ast::is_emitted_producer(producer))
            .cloned()
            .collect::<BTreeSet<_>>(),
        ast::emitted_producers(&root()),
        "actual artifact/event/native Android producers differ from the manifest",
    );
}

#[test]
fn real_runtime_registry_factories_publish_exactly_the_recorded_operation_sets() {
    use import_core::processing::ImportAnalysisMode;
    use structure_runtime::structure_runtime::register_layer_analysis;
    use structure_runtime::structure_runtime::register_native_catalog;
    use structure_runtime::structure_runtime::register_native_ceph;
    use structure_runtime::structure_runtime::register_native_discovery;
    use structure_runtime::structure_runtime::register_native_topology;
    use structure_runtime::structure_runtime::register_selected_native_processing;
    use structure_runtime::structure_runtime::registered_registry;
    use structure_runtime::structure_runtime::ExecutableRegistry;
    use structure_runtime::structure_runtime::NativeProcessingSelection;
    let manifest = load();
    let registry = &manifest.production_registry;
    let runtime_sets = ids(registry
        .runtime_registrations
        .iter()
        .map(|value| value.id.as_str()));
    assert_eq!(
        runtime_sets,
        BTreeSet::from([
            "runtime.registered",
            "runtime.native-discovery",
            "runtime.native-catalog",
            "runtime.native-ceph",
            "runtime.native-processing",
            "runtime.native-topology",
            "runtime.layer-analysis",
        ])
    );
    assert!(!registry.production_factories.is_empty());
    for factory in &registry.production_factories {
        code(&root(), &factory.code);
        strings(&factory.symbols, true);
        strings(&factory.limits, true);
        assert_eq!(
            ast::registration_calls(&ast::read(&root(), &factory.code.path)),
            factory.symbols.iter().cloned().collect(),
        );
    }
    for registration in &registry.runtime_registrations {
        code(&root(), &registration.code);
        text(&registration.activation);
        strings(&registration.descriptors, true);
        let mut actual = ExecutableRegistry::new(64).unwrap();
        match registration.id.as_str() {
            "runtime.registered" => actual = registered_registry().unwrap(),
            "runtime.native-discovery" => register_native_discovery(&mut actual).unwrap(),
            "runtime.native-catalog" => {
                register_native_catalog(&mut actual, vec![], None, None).unwrap()
            }
            "runtime.native-ceph" => register_native_ceph(&mut actual).unwrap(),
            "runtime.native-processing" => register_selected_native_processing(
                &mut actual,
                vec![],
                structure_runtime::structure_runtime::NativeProcessingSettings {
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    max_workers: None,
                    projection_policy: Default::default(),
                },
                NativeProcessingSelection::All,
                Default::default(),
                None,
            )
            .unwrap(),
            "runtime.native-topology" => register_native_topology(&mut actual).unwrap(),
            "runtime.layer-analysis" => register_layer_analysis(&mut actual).unwrap(),
            other => panic!("unreviewed actual runtime factory {other}"),
        }
        let descriptors = actual
            .descriptors()
            .into_iter()
            .map(|descriptor| format!("{}/{}", descriptor.adapter_id, descriptor.operation_id))
            .collect::<BTreeSet<_>>();
        assert_eq!(
            descriptors,
            registration
                .descriptors
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>(),
            "runtime factory {}",
            registration.id
        );
    }
    let bitlocker = &registry.bitlocker_registration;
    code(&root(), &bitlocker.code);
    code(&root(), &bitlocker.definition);
    strings(&bitlocker.descriptors, true);
    strings(&bitlocker.limits, true);
    let kinds = ast::registered_loop_kinds(&ast::read(&root(), &bitlocker.code.path), "register");
    let constants = ast::constants(&ast::read(
        &root(),
        "crates/structure-runtime/src/structure_runtime/native_unlocked_catalog.rs",
    ));
    let operations = ast::match_string_values(
        &ast::read(&root(), &bitlocker.definition.path),
        "operation_id",
        &constants,
    );
    assert_eq!(kinds, operations.keys().cloned().collect());
    let adapter = &constants["UNLOCKED_CATALOG_ADAPTER"];
    assert_eq!(
        operations
            .values()
            .map(|operation| format!("{adapter}/{operation}"))
            .collect::<BTreeSet<_>>(),
        bitlocker.descriptors.iter().cloned().collect(),
    );
    let plugins = &registry.dynamic_plugins;
    assert_eq!(plugins.identity, "plugin_id");
    assert_eq!(plugins.inventory_status, "runtime_dependent_not_attested");
    assert_eq!(plugins.producer_id, "loaded_plugin_metadata.plugin_id");
    text(&plugins.uniqueness);
    strings(&plugins.limits, true);
    code(&root(), &plugins.registration);
    code(&root(), &plugins.production_query);
}
