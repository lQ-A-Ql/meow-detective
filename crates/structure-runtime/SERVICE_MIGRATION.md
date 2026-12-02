# Structure Runtime 服务归属

下列 46 个 production 文件从 `crates/app-services/src/` 迁至
`crates/structure-runtime/src/`。每行列出的相对路径保持一致，原文件已经移除。

| 服务模块 | 相对路径 |
| --- | --- |
| 执行 | `structure_run_service.rs` |
| 执行 | `structure_run_service/bootstrap.rs` |
| 执行 | `structure_run_service/bootstrap_observation.rs` |
| 执行 | `structure_run_service/completion.rs` |
| 执行 | `structure_run_service/completion_scopes.rs` |
| 执行 | `structure_run_service/content.rs` |
| 执行 | `structure_run_service/execution.rs` |
| 执行 | `structure_run_service/input_seeds.rs` |
| 执行 | `structure_run_service/production_registry.rs` |
| 执行 | `structure_run_service/submission.rs` |
| 执行 | `structure_run_service/worker_limits.rs` |
| 控制 | `structure_run_control_service.rs` |
| 控制 | `structure_run_control_service/cancellation.rs` |
| 控制 | `structure_run_control_service/error.rs` |
| 控制 | `structure_run_control_service/metadata.rs` |
| 控制 | `structure_run_control_service/planning.rs` |
| 控制 | `structure_run_control_service/retry.rs` |
| 控制 | `structure_run_control_service/start.rs` |
| 控制 | `structure_run_control_service/worker.rs` |
| 查询 | `structure_run_query_service.rs` |
| 查询 | `structure_run_query_service/bootstrap_activity.rs` |
| 查询 | `structure_run_query_service/coverage_summary.rs` |
| 查询 | `structure_run_query_service/coverage_summary/ranges.rs` |
| 查询 | `structure_run_query_service/coverage_summary/selector.rs` |
| 查询 | `structure_run_query_service/coverage_summary/spaces.rs` |
| 查询 | `structure_run_query_service/cursor.rs` |
| 查询 | `structure_run_query_service/error.rs` |
| 查询 | `structure_run_query_service/input.rs` |
| 查询 | `structure_run_query_service/mapping.rs` |
| 查询 | `structure_run_query_service/pagination.rs` |
| 查询 | `structure_run_query_service/query.rs` |
| 查询 | `structure_run_query_service/receipt.rs` |
| 查询 | `structure_run_query_service/snapshot.rs` |
| 导入 | `structure_import_service.rs` |
| 导入 | `structure_import_service/outcome.rs` |
| 导入 | `structure_import_service/outcome_counts.rs` |
| 导入 | `structure_import_service/preparation.rs` |
| 导入 | `structure_import_service/processing.rs` |
| 导入 | `structure_import_service/submission.rs` |
| 来源查询 | `evidence_lineage_service.rs` |
| 来源查询 | `evidence_lineage_service/cursor.rs` |
| 来源查询 | `evidence_lineage_service/error.rs` |
| 来源查询 | `evidence_lineage_service/page.rs` |
| 来源查询 | `evidence_lineage_service/projection.rs` |
| 来源查询 | `evidence_lineage_service/query.rs` |
| 来源查询 | `evidence_lineage_service/traversal.rs` |

## 测试归属

以下 6 个文件从 `crates/app-services/tests/` 迁至
`crates/structure-runtime/tests/`，相对路径保持一致，原文件已经移除。

| 相对路径 | 用途 |
| --- | --- |
| `unit/structure_coverage_summary.rs` | 领域 coverage 投影回归 |
| `unit/structure_coverage_selectors.rs` | 未解析 selector 投影回归 |
| `unit/structure_run_completion.rs` | 发布事务与来源撤销回归 |
| `support/structure_coverage_values.rs` | 领域覆盖度与大整数测试值 |
| `support/structure_case_fixture.rs` | 实际 SQLite 案件 fixture |
| `support/structure_runtime_fixture.rs` | 实际 RAW 来源、摘要与原生存储 fixture |

`structure_run_query_service/coverage_summary.rs` 和
`structure_run_service/completion.rs` 保留指向所属包 `tests/unit/` 的测试桥接。

`crates/app-services/tests/unit/structure_run_query_mapping.rs` 已移除，
production `mapping.rs` 的对应私有测试桥接已移除。
原有三项断言通过以下 app integration 测试调用公开查询 API：

| 测试文件 | 保留的断言 |
| --- | --- |
| `crates/app-services/tests/structure_run_query_bootstrap/schema.rs` | bootstrap 明确 kind；拒绝 unknown、null、数字和缺失 kind |
| `crates/app-services/tests/structure_run_query_bootstrap/schema.rs` | 普通活动使用严格 schema；拒绝 bootstrap 标签和额外字段 |
| `crates/app-services/tests/structure_run_query_bootstrap/snapshot.rs` | 分页 high-water 之后生成的实际 intake 结果不可进入历史页面 |

这三个测试使用实际 RAW 导入或 intake。schema 回归将不合法正文写入隔离案件，
保留 SQLite 约束和触发器，并由公开查询服务拒绝。high-water 回归通过原有
intake 与仓储事务保存实际 capture、receipt 和活动结果。

`structure_run_query_bootstrap.rs`、`structure_run_query_coverage.rs` 及
`structure_run_query_coverage/namespace.rs` 保留在 app integration 测试目录，
直接导入 `structure_runtime` 服务，真实 capability port 由 app 提供。

## 跨包入口

`lib.rs` 导出五组服务模块。应用和桌面调用者直接引用：

```rust
structure_runtime::structure_run_service
structure_runtime::structure_run_control_service
structure_runtime::structure_run_query_service
structure_runtime::structure_import_service
structure_runtime::evidence_lineage_service
```

保留原参数与返回值的公共共享入口：

- `structure_run_control_service::schedule_owned_run`
- `structure_run_control_service::publish_job_outcome`
- `structure_run_query_service::project_run_state`

服务的 capability 参数为同 package 核心的 `RuntimeCapabilityPort` trait，
app 保留具体实现。核心位于 `crate::structure_runtime`，
跨包调用使用 `structure_runtime::structure_runtime`。
后续核心及来源发布迁移文件见 `CORE_MIGRATION.md`。

应用侧其他测试复用新位置的真实 fixture：

- 从 `crates/app-services/tests/*.rs` 引用时，路径为
  `../../structure-runtime/tests/support/structure_runtime_fixture.rs` 或
  `../../structure-runtime/tests/support/structure_case_fixture.rs`。
- 从 `crates/app-services/tests/support/*.rs` 引用时，路径为
  `../../../structure-runtime/tests/support/structure_runtime_fixture.rs` 或
  `../../../structure-runtime/tests/support/structure_case_fixture.rs`。

workspace、Cargo、各包根模块、外部调用方和工程预算由父任务统一维护。

应用侧共享 fixture 引用需要随调用方更新的文件：

| app 测试相对路径 | 共享 fixture |
| --- | --- |
| `structure_intake_recovery.rs` | `structure_runtime_fixture.rs` |
| `structure_import_service.rs` | `structure_case_fixture.rs` |
| `structure_import_observation.rs` | `structure_case_fixture.rs` |
| `structure_run_query_receipts.rs` | `structure_runtime_fixture.rs` |
| `structure_run_bootstrap.rs` | `structure_runtime_fixture.rs` |
| `structure_run_control_service.rs` | `structure_runtime_fixture.rs` |
| `structure_runtime_registration.rs` | `structure_runtime_fixture.rs` |
| `structure_run_service.rs` | `structure_runtime_fixture.rs` |
| `structure_run_revision_race.rs` | `structure_runtime_fixture.rs` |
| `structure_lineage_range_native.rs` | `structure_runtime_fixture.rs` |
| `structure_run_service_failures.rs` | `structure_runtime_fixture.rs` |
| `structure_run_intake_edges.rs` | `structure_runtime_fixture.rs` |
| `support/evidence_lineage_query_fixture.rs` | `structure_runtime_fixture.rs` |
| `support/structure_import_outcome_fixture.rs` | `structure_case_fixture.rs` |
