# Structure Runtime 核心归属

本次使用文件编辑工具的 `Move to` 将现有实现和测试迁入所属 package。
核心模块、函数签名、持久化身份及测试断言保持原有职责。

| 原目录 | 当前目录 | 文件数 |
| --- | --- | --- |
| `crates/source-reconstruction/src/structure_runtime/` | `crates/structure-runtime/src/structure_runtime/` | 155 个 Rust 文件及 `target_control/INTEGRATION.md` |
| `crates/source-reconstruction/src/evidence_lineage.rs` 和 `evidence_lineage/` | `crates/structure-runtime/src/evidence_lineage.rs` 和 `evidence_lineage/` | 29 个 Rust 文件 |
| 下列 `crates/source-reconstruction/tests/` 文件 | `crates/structure-runtime/tests/` | 65 个 Rust 文件 |

旧 package 的 `lib.rs` 已移除两个模块声明。
应用调用 `structure_runtime::structure_runtime` 和
`structure_runtime::evidence_lineage`；新 package 内使用
`crate::structure_runtime` 和 `crate::evidence_lineage`。
原生重建用例仍通过 `source_reconstruction` 依赖调用。

## 核心 Rust 文件

以下路径相对于两个 package 的 `src/`，迁移前后相同：

```text
structure_runtime/mod.rs
structure_runtime/activity.rs
structure_runtime/activity_registration.rs
structure_runtime/analysis.rs
structure_runtime/analysis/ceph.rs
structure_runtime/analysis/ceph/osd.rs
structure_runtime/analysis/guest_linux.rs
structure_runtime/analysis/kubernetes.rs
structure_runtime/analysis/planning.rs
structure_runtime/analysis/source.rs
structure_runtime/analysis_inputs.rs
structure_runtime/analysis_result.rs
structure_runtime/capability_port.rs
structure_runtime/completion_fence.rs
structure_runtime/coordinator.rs
structure_runtime/coordinator_drive.rs
structure_runtime/coordinator_work.rs
structure_runtime/dag.rs
structure_runtime/execution.rs
structure_runtime/frontier.rs
structure_runtime/frontier/capability_index.rs
structure_runtime/frontier/pending_bindings.rs
structure_runtime/goal_requirements.rs
structure_runtime/goal_requirements/analysis.rs
structure_runtime/goal_requirements/applicability.rs
structure_runtime/goal_requirements/bootstrap.rs
structure_runtime/goal_requirements/completion.rs
structure_runtime/goal_requirements/consumers.rs
structure_runtime/goal_requirements/default_metadata.rs
structure_runtime/goal_requirements/input_adapter.rs
structure_runtime/goal_requirements/input_adapter/definition.rs
structure_runtime/goal_requirements/input_adapter/output.rs
structure_runtime/goal_requirements/layer_inputs.rs
structure_runtime/goal_requirements/matching.rs
structure_runtime/goal_requirements/native_scope.rs
structure_runtime/goal_requirements/outputs.rs
structure_runtime/goal_requirements/producer.rs
structure_runtime/goal_requirements/profiles.rs
structure_runtime/goal_requirements/publication.rs
structure_runtime/goal_requirements/registration.rs
structure_runtime/goal_requirements/seeds.rs
structure_runtime/lineage_completion.rs
structure_runtime/namespace_file_verifier.rs
structure_runtime/namespace_processing.rs
structure_runtime/namespace_run.rs
structure_runtime/namespace_run/page.rs
structure_runtime/native_catalog.rs
structure_runtime/native_catalog/capability.rs
structure_runtime/native_catalog/definition.rs
structure_runtime/native_catalog/errors.rs
structure_runtime/native_catalog/execute.rs
structure_runtime/native_catalog/namespace.rs
structure_runtime/native_catalog/namespace_definition.rs
structure_runtime/native_catalog/namespace_execution.rs
structure_runtime/native_catalog/namespace_file_receipts.rs
structure_runtime/native_catalog/namespace_operation.rs
structure_runtime/native_catalog/namespace_pages.rs
structure_runtime/native_catalog/namespace_result.rs
structure_runtime/native_catalog/namespace_storage.rs
structure_runtime/native_catalog/operation.rs
structure_runtime/native_catalog/prepared_input.rs
structure_runtime/native_catalog/published_execution.rs
structure_runtime/native_catalog/published_operation.rs
structure_runtime/native_catalog/published_query.rs
structure_runtime/native_catalog/published_result.rs
structure_runtime/native_catalog/published_seed.rs
structure_runtime/native_catalog/validation.rs
structure_runtime/native_ceph.rs
structure_runtime/native_ceph/binding.rs
structure_runtime/native_ceph/capabilities.rs
structure_runtime/native_ceph/cephfs.rs
structure_runtime/native_ceph/collection.rs
structure_runtime/native_ceph/errors.rs
structure_runtime/native_ceph/evidence.rs
structure_runtime/native_ceph/inventory_dependencies.rs
structure_runtime/native_ceph/payload.rs
structure_runtime/native_ceph/planning.rs
structure_runtime/native_ceph/publication.rs
structure_runtime/native_ceph/rbd.rs
structure_runtime/native_ceph/scope.rs
structure_runtime/native_ceph/source.rs
structure_runtime/native_ceph/validation.rs
structure_runtime/native_discovery.rs
structure_runtime/native_discovery/binding.rs
structure_runtime/native_discovery/catalog_input.rs
structure_runtime/native_discovery/collection.rs
structure_runtime/native_discovery/inputs.rs
structure_runtime/native_discovery/materialization.rs
structure_runtime/native_discovery/payload.rs
structure_runtime/native_discovery/probe.rs
structure_runtime/native_discovery/probe_execution.rs
structure_runtime/native_discovery/source_seed.rs
structure_runtime/native_discovery/validation.rs
structure_runtime/native_processing.rs
structure_runtime/native_processing/binding.rs
structure_runtime/native_processing/control.rs
structure_runtime/native_processing/definition.rs
structure_runtime/native_processing/execute.rs
structure_runtime/native_processing/output.rs
structure_runtime/native_processing/selection.rs
structure_runtime/native_processing/settings.rs
structure_runtime/native_read_trace/mod.rs
structure_runtime/native_read_trace/error.rs
structure_runtime/native_read_trace/reader.rs
structure_runtime/native_read_trace/records.rs
structure_runtime/native_read_trace/storage.rs
structure_runtime/native_read_trace/writer.rs
structure_runtime/native_read_trace/writer/page.rs
structure_runtime/native_read_trace/writer/state.rs
structure_runtime/native_result.rs
structure_runtime/native_unlocked_catalog.rs
structure_runtime/persistence.rs
structure_runtime/proof.rs
structure_runtime/proof_state.rs
structure_runtime/read_plan_proof.rs
structure_runtime/readiness.rs
structure_runtime/receipt_storage.rs
structure_runtime/registered.rs
structure_runtime/registered/completion.rs
structure_runtime/registered/definition.rs
structure_runtime/registered/derived.rs
structure_runtime/registered/derived_operation.rs
structure_runtime/registered/derived_plan.rs
structure_runtime/registered/range.rs
structure_runtime/registered/source.rs
structure_runtime/registry.rs
structure_runtime/report.rs
structure_runtime/report_availability.rs
structure_runtime/report_targets.rs
structure_runtime/run_resources.rs
structure_runtime/run_resources/reader.rs
structure_runtime/stored_output.rs
structure_runtime/target_control.rs
structure_runtime/target_control/bootstrap.rs
structure_runtime/target_control/cancellation.rs
structure_runtime/target_control/coordination.rs
structure_runtime/target_control/demand.rs
structure_runtime/target_control/error.rs
structure_runtime/target_control/execution_consumers.rs
structure_runtime/target_control/history.rs
structure_runtime/target_control/persistence.rs
structure_runtime/target_control/preparation.rs
structure_runtime/target_control/preparation_inputs.rs
structure_runtime/target_control/publication.rs
structure_runtime/target_control/relations.rs
structure_runtime/target_control/results.rs
structure_runtime/target_control/retry.rs
structure_runtime/target_control/roots.rs
structure_runtime/target_control/runtime.rs
structure_runtime/target_control/selection.rs
structure_runtime/workers.rs
structure_runtime/workers/lifecycle.rs
structure_runtime/workers/limits.rs
structure_runtime/workers/messages.rs
structure_runtime/workers/runner.rs
```

## 来源发布 Rust 文件

以下路径相对于两个 package 的 `src/`，迁移前后相同：

```text
evidence_lineage.rs
evidence_lineage/analysis.rs
evidence_lineage/definition.rs
evidence_lineage/error.rs
evidence_lineage/manifest.rs
evidence_lineage/namespace.rs
evidence_lineage/native.rs
evidence_lineage/native_mapping.rs
evidence_lineage/native_observations.rs
evidence_lineage/origin.rs
evidence_lineage/page_storage.rs
evidence_lineage/page_writer.rs
evidence_lineage/pages.rs
evidence_lineage/pending.rs
evidence_lineage/preparation.rs
evidence_lineage/projection.rs
evidence_lineage/publication.rs
evidence_lineage/range.rs
evidence_lineage/range_trace.rs
evidence_lineage/range_trace/spool.rs
evidence_lineage/range_trace/support.rs
evidence_lineage/range_trace/support/aggregate.rs
evidence_lineage/range_trace/support/cache.rs
evidence_lineage/range_trace/support/content.rs
evidence_lineage/range_trace/support/groups.rs
evidence_lineage/range_trace/support/members.rs
evidence_lineage/recovery.rs
evidence_lineage/recovery_manifest.rs
evidence_lineage/source_metadata.rs
```

## 测试文件

以下路径相对于两个 package 的 `tests/`。
唯一名称变更为原 core 的 `support/structure_runtime_fixture.rs`
迁至 `support/core_runtime_fixture.rs`，其调用方同步更新；
先前迁入的 service fixture 保留原名。

```text
namespace_processing_identity.rs
production_capability_manifest.rs
structure_analysis_inputs.rs
structure_layer_analysis.rs
structure_legacy_native_readers.rs
structure_namespace_file_verifier.rs
structure_namespace_run.rs
structure_namespace_run_review.rs
structure_native_catalog_probe.rs
structure_native_operation_trace.rs
structure_native_physical_scope.rs
structure_native_trace_persistence.rs
structure_receipt_shared_native.rs
structure_runtime_cephfs_existing.rs
structure_runtime_dag.rs
structure_runtime_derived_native.rs
structure_runtime_execution.rs
structure_runtime_frontier.rs
structure_runtime_goal_requirements.rs
structure_runtime_native_catalog.rs
structure_runtime_native_ceph.rs
structure_runtime_native_ceph_real.rs
structure_runtime_native_discovery.rs
structure_runtime_native_processing.rs
structure_runtime_owner.rs
structure_runtime_publication_race.rs
structure_runtime_review.rs
structure_runtime_run_resources.rs
structure_runtime_source_activity.rs
structure_runtime_target_control.rs
structure_runtime_target_control_cancellation.rs
structure_runtime_target_control_execution.rs
structure_selected_native_plan.rs
support/core_runtime_fixture.rs
support/native_catalog_prepared.rs
support/native_catalog_runtime_execution.rs
support/native_catalog_runtime_fixture.rs
support/native_catalog_runtime_input.rs
support/native_catalog_runtime_namespace.rs
support/native_catalog_runtime_observed.rs
support/native_catalog_runtime_query.rs
support/native_catalog_runtime_registry.rs
support/native_catalog_runtime_state.rs
support/native_discovery_fixture.rs
support/native_lineage_namespace.rs
support/native_lineage_query.rs
support/native_operation_trace.rs
support/native_processing_runtime.rs
support/production_capability_manifest_ast.rs
support/production_capability_manifest_registry.rs
support/production_capability_manifest_required.rs
support/sealed_native_trace.rs
support/structure_layer_fixture.rs
support/structure_runtime_derived_admission.rs
support/structure_runtime_derived_fixture.rs
support/structure_runtime_derived_identity.rs
support/structure_runtime_run.rs
support/target_control_btrfs.rs
support/target_control_fixture.rs
support/target_control_reader.rs
support/target_control_runtime.rs
support/target_control_wait.rs
unit/structure_analysis_source.rs
unit/structure_runtime_persistence.rs
unit/structure_runtime_workers.rs
```

原 `structure_facts`、cluster、derived-source、mount 等原生用例和对应测试
继续归属 `source-reconstruction`。
三处 core 私有测试桥接保留原相对目录深度。
治理 manifest JSON 的实际路径由原 owner 更新。

## 模块与依赖修改

```text
Cargo.toml
crates/structure-runtime/Cargo.toml
crates/structure-runtime/src/lib.rs
crates/source-reconstruction/src/lib.rs
crates/source-reconstruction/src/derived_source_service.rs
crates/source-reconstruction/src/derived_source_service/authorized.rs
crates/source-reconstruction/src/cluster_service.rs
crates/source-reconstruction/src/cluster_service/kubernetes_read.rs
```

workspace 提供原治理测试所需的 `syn`（`full`、`visit`）；
新 package 的 dev dependencies 接入 `syn` 和 `ceph-wire`。
normal 内部依赖保持现有方向：
`app-services → structure-runtime → source-reconstruction`。

`derived_source_service::authorized` 公开原五项跨包入口：
`AuthorizedRbdInputs`、`load_rbd_inputs`、
`AuthorizedRbdMaterialization`、`materialize_rbd_source_from_inputs`、
`validate_rbd_registration`。
`cluster_service::read_and_parse` 的原函数和根 re-export 公开。

## 新包服务引用修改

以下路径相对于 `crates/structure-runtime/`：

```text
src/structure_import_service.rs
src/structure_import_service/outcome_counts.rs
src/structure_import_service/processing.rs
src/structure_run_control_service.rs
src/structure_run_control_service/start.rs
src/structure_run_control_service/worker.rs
src/structure_run_event_service/scope.rs
src/structure_run_query_service/mapping.rs
src/structure_run_service.rs
src/structure_run_service/bootstrap.rs
src/structure_run_service/bootstrap_observation.rs
src/structure_run_service/completion.rs
src/structure_run_service/completion_scopes.rs
src/structure_run_service/content.rs
src/structure_run_service/execution.rs
src/structure_run_service/input_seeds.rs
src/structure_run_service/production_registry.rs
src/structure_run_service/submission.rs
tests/unit/structure_run_completion.rs
```

迁入核心的 `analysis/kubernetes.rs`、
`native_discovery/materialization.rs` 以及
`native_ceph/{errors,planning,publication,rbd}.rs`
将原重建模块引用改为 `source_reconstruction`。

## 应用直接调用者

以下路径相对于 `crates/app-services/`，只更新实际 core 引用：

```text
src/structure_run_capabilities.rs
src/structure_unlocked_import_service.rs
src/bitlocker_service/catalog.rs
src/bitlocker_service/error.rs
src/bitlocker_service/catalog/access.rs
src/bitlocker_service/catalog/configuration.rs
src/bitlocker_service/catalog/definition.rs
src/bitlocker_service/catalog/execution.rs
src/bitlocker_service/catalog/operation.rs
src/post_import_service/result.rs
tests/btrfs_large_namespace_native.rs
tests/structure_lineage_range_native.rs
tests/structure_runtime_registration.rs
tests/structure_run_control_service.rs
tests/structure_run_revision_race.rs
tests/structure_run_service.rs
tests/structure_run_service_failures.rs
tests/structure_run_query_coverage/diagnostics.rs
tests/support/evidence_lineage_query_fixture.rs
tests/support/native_source_processing.rs
tests/support/structure_run_query_fixture.rs
tests/unit/bitlocker_catalog.rs
```

## 验证归属

迁移执行者未运行 Cargo 或提交 Git。
父任务负责 desktop check 和实际生产入口定向测试。
新 package 的治理额度由父任务 review，现有 package 额度保持。
本文件记录物理归属及调用位置，原始验收清单保持只读。
