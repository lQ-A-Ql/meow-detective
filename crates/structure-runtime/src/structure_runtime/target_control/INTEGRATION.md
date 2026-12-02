# 目标控制接入

`Coordinator` 保存原始 `StructureRequest`，使用既有 `ActivityDag`、WorkKey、Frontier、
Readiness、活动仓储和 TaskManager。`TargetConsumers` 记录真实 subject、输入 alias 和
已提交 capability producer；`DemandPlan` 计算当前选择需要的依赖闭包。

## 已接入的运行入口

- `coordinator.rs`：创建控制上下文，插入候选定义后登记当前所需活动，过滤当前 attempt 的报告。
- `coordinator_drive.rs`：发现、派发和等待期间读取准确 owner 的持久控制快照。
- `coordinator_work.rs`：处理完成消息前更新需求；取消活动沿既有状态迁移保存。
- `workers/messages.rs`：每个 work item 携带 `ActivityConsumers` 和自己的取消信号。
- `workers/runner.rs`：执行使用当前活动信号，返回完成消息前验证持久消费者需求。
- `persistence::require_running_activity`：原生发布回调在调用方事务中校验消费者仍然有效。

显式 targets 的消费者保持原 selector identity。空 targets 使用实际 Source/Target
subject identity；Intake alias 只读取 `StructureRunControlRepo::bootstrap_aliases` 中已保存的
Frozen/Observed 关联。历史关联不重新授权读取。

`RunControlScope::Targets` 的选择与取消通过实际 alias 解析。重试仅登记选中目标与其必要
依赖。`Run` 重试依据原 attempt 的结果、失败活动、输出完整性与 availability 选择所需目标。
历史成功 proof 不直接成为新 attempt 的 proof；必要读取在当前 attempt 建立真实证明。

## Bootstrap 前的实际选择

公开只读接口为：

```rust
pub fn prepare_attempt_selection(
    connection: &Connection,
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<RunAttemptSelection, RuntimeError>;
```

应用入口在 bootstrap 前调用该函数，并通过
`StructureRunControlRepo::record_attempt_selection` 保存结果。
`target_ids` 保存取消前的固定目标；`work_keys` 和 `input_source_ids` 保存必要工作与原始输入。
运行器每轮登记实际所需活动时单调追加 WorkKey。选择计算复用原 DAG、已保存 producer
关系、历史结果和 availability，不打开原始证据。

输入准入使用 `required_input_source_ids(owner)`。所有原 Registered captures 以及未选中、
已 Frozen/Observed 输入的历史 capture metadata 可以保留在 `source_scope` 中；
只有必要输入创建 seed、注册原生输入或执行 bootstrap。尚未生成 capture 的输入保留其实际
input identity。bootstrap alias 出现后，固定目标记录保持原值。

本 attempt 的必要 Intake 失败结果可通过以下接口读取：

```rust
pub fn bootstrap_failed_targets(
    connection: &Connection,
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<Vec<TargetResult>, RuntimeError>;
```

该函数读取当前 attempt 保存的实际 `Failed` bootstrap 记录，为尚待完成的显式选中目标提供
`NeedsEvidence`、`Unresolved(selector)` 和 `RequiredDependencyFailed` 候选结果。
Runtime 报告通过 `entry.or_insert` 保留已有实际目标结果。
应用入口在没有 capture、直接完成失败运行的分支中也需要保存这些结果。
空 targets 的输入失败继续保留在原输入记录，不生成 capture、版本或读取证明。

## 必要分析消费者

显式目标依赖实际 Target subject、定义依赖和已发布 capability producer。
Source subject 的原生分析只关联其实际输入覆盖的完整 namespace 根，要求 snapshot、root、
query 和 native ordering 符合实际输入；范围、文件和子目录选择保留独立读取结果及具名分析缺口。
空 targets 的自动 Inventory + Analyze 请求依据实际能力选择分析来源。
文件 namespace 包括派生 LV、Btrfs、RBD；Ceph OSD metadata、CephFS namespace 和 Kubernetes
ResourceRecords 分别复用对应原生分析器。物理成员保留 Inventory 和必要依赖关系；
仅具备 metadata 的来源通过对应分析器的实际 receipt 完成 Analyze。
整个请求缺少适用分析来源时保存 request 消费者的 typed 缺口。
单独 Analyze 的来源请求和显式 targets 始终返回逐项完成或不适用结果。

`RuntimeReport.goal_results` 保存具名 consumer/goal/profile 完成 metadata，引用实际活动和
receipt。Range 活动执行自身读取；其他目标需求由各自结果计算。
所有适用需求 Verified 才能完成成功；存在已验证输出与未完成需求时为 Partial，
没有已验证输出时为 Failed。原始 `TargetResult` 与分析完成 metadata 分别保留。

注册入口使用 `goal_requirements::validate_analysis_profiles` 逐项检查全部声明，
通过 `register_requested_analysis` 注册原生选择与既有 layer profiles，
并使用 `requested_layer_analysis_seeds` 复用实际 published-generation 种子。
运行中发布原生 namespace/member 能力时，`layer-analysis-inputs` 活动验证原始输入证明，
调用同一 `analysis_source_seeds` 生成适用的 layer 输入，并以实际 Snapshot receipt 发布。
输入关联同一来源 revision、generation 和运行 scope；KV 范围继续保留 Observed 完整性。
默认 `native-import` 注册适用的文件处理、存储 metadata 和控制面分析器，
Guest artifacts 使用原生处理中的单一 producer。

原生处理注册公开 `NativeProcessingSelection::{All, Artifacts, Timeline}`，
分别对应 `native-import`、`native-artifacts`、`native-timeline`。
`from_profiles(&BTreeSet<String>)` 返回 `Result<Option<Self>, RuntimeError>`；
仅声明有效 layer profiles 时返回 `None`；未知名称返回 `UnknownProfile`，
多个原生选择返回 `ConflictingNativeProfiles`。
调用方将 selection 传入
`register_selected_native_processing(registry, inputs, analysis_mode, max_workers, projection_policy, selection, progress)`。
默认原生处理传入`NativeProcessingSelection::All`。
原生注册接口末尾接收 `Option<Arc<dyn NativeProcessingProgress>>`，
`register_requested_analysis` 使用同一参数转发实际进度。

## Goal 结果持久化和最终事务

公开存储接口为
`StructureRunRepo::record_goal_results_in_transaction(owner, &StructureGoalReport)`；
历史查询为 `goal_results(&RunKey, attempt_id)`。固定 schema 为
`structure-goal-results-v1`。最终 Immediate 事务中先对同一报告调用
`goal_requirements::guard_goal_publication`，然后保存 metadata 并据调整后的结果分类。
该检查只更新取消结果，不更新历史正文、receipt 或来源授权。

存储沿用 `structure_run_events`：`GoalResultRecorded` 保存具名结果头，
`GoalSupportRecorded` 每次保存实际 work/receipt 关联。每个事件保持原 4096 字节预算，
读取按已有 sequence 边界每页 128 行聚合完整关系；引用按实际 work key 查询，
没有另建全 attempt 活动索引。重试直接消费原 attempt 的具名结果和原 DAG。

零 capture 的失败入口调用
`goal_requirements::bootstrap_goal_report(connection, owner, submission)`，
逐项使用当前 attempt 必要输入的实际 Failed 记录和 input subject identity 构造结果，
完整保存各输入的原始失败类别与实际 work key。
显式目标结果继续使用 `target_control::bootstrap_failed_targets`，不生成 capture 或 view。

事件 IPC 镜像位于 `transport::dto::structure_run` 及
`frontend/src/types/structureGoal.ts`。具名结果头和单项支持事件分别传输；
`errorJson` 和 summary 中的原生报告保持 JSON 文本。
`StructureGoalMetadataDto.diagnostic` 从 domain 失败值直接生成封闭类型投影；
资源数值使用 canonical decimal string，前端通过 `StructureGoalDiagnostic` 显示。
查询投影入口为 `structure_run_query_service::goal_diagnostic::project`，
原始 `errorJson` 保持原文。

## 活动取消和物理读取

活动使用独立 token。成功、失败或取消的活动从活动 token 集合移除。
物理单元共享与消费者退出由既有 `LeafCache`、`LeafAdmission` 和 `VerificationBatch`
负责。已完成目标保存其证明，不占用运行中活动的取消需求。

`VerificationBatch` 将调用方取消、超时和资源失败保留在该次调用中。
相同 receipt 的等待通过既有 receipt entry 的条件变量检查取消和 deadline。
内容损坏、摘要不符、覆盖缺失或来源失效继续撤销对应来源证明。

`coordinator.rs` 的 batch 构造统一配置
`native_read_trace::NativeTraceFactory::new(case_root, resource_policy)`。
`new/new_deep` 返回的同一个 batch 在首次验证前调用 `with_native_trace(Arc::new(factory))`，
随后通过原有 `Arc<VerificationBatch>` 供全部 workers 使用。
工厂构造错误通过 `RuntimeError::Io(std::io::Error::other(error))` 保留原始原因。

## 队列资源许可

实际队列类型为 `ActivityWorkerPool<ResourcePermit>`。派发前调用同一
`RunResources::try_activity` 申请输出页面许可；暂时 Busy 时将工作保留在既有 ready 集合，
在有界等待期间继续读取控制意图。外层活动不申请 CPU。

许可随 work item 进入完成消息，在协调器完成成功、失败或取消处理后释放。
`ExecutionContext.resources` 和 `WorkerContext.resources` 指向同一 `RunResources`。
原生处理的 `run_budget` 及既有工作线程使用同一资源池作用域。

## 完成事务的必要接入

`completion_fence.rs` 由父任务整合，顺序为：

1. 事务外完成原有正文封存和 `stored_output::prepare`。
2. 建立现有 Immediate 事务和输入、输出 fence。
3. 调用
   `control.guard_publication(&transaction, &owner, start.request, dag, key, &mut output.target_results)`。
4. 对已有 checkpoint 调用
   `stored_output::with_target_results(checkpoint, &output.target_results)`。
   该函数只生成 metadata，不访问 Fjall。
5. 在同一事务保存实际 receipt、调整后的 checkpoint 和活动成功状态，然后提交。
6. 发布同一份经过过滤的 `output`。

`with_target_results` 将取消结果移至只供原始输出验证使用的 metadata。
恢复先验证原生正文与原始结果，再恢复允许发布的结果集合。
输出 checkpoint 始终按 `activity.output_receipt` 查询；availability 另行查询。
已标记 unavailable 的成功输出保留历史状态和 receipt，当前执行不复用其正文。

`Coordinator::validate_inputs` 完成来源授权检查后，`layer-analysis-inputs` 输出调用
`goal_requirements::input_adapter::validate_inputs(definition, analysis, &self.capabilities)`；
此接口核对原始输入 capability 与 sealed 参数的精确关联。
`ActivityOutput::validate` 调用同模块的 `validate_output` 核对 sealed 正文与实际 capability 集合。

## 公开上下文

`ExecutionContext` 必须包含：

```rust
pub resources: &'a RunResources,
pub consumers: &'a ActivityConsumers,
```

Runtime 的 `ActivityConsumers` 来自实际 DAG 需求，包含 work identity、owner、消费者和 alias。
直接执行单个原生活动的测试通过 `ActivityConsumers::direct(&definition)` 创建其真实 subject
消费者，并构造满足请求预算的实际 `RunResources`。

## 定向回归

本目录回归由父任务执行 Cargo：

```powershell
cargo test -p source-reconstruction --test structure_runtime_target_control
cargo test -p source-reconstruction --test structure_runtime_target_control_execution
cargo test -p source-reconstruction --test structure_runtime_target_control_cancellation
cargo test -p source-reconstruction --test structure_runtime_execution
cargo test -p source-reconstruction --test structure_runtime_native_processing
cargo test -p source-reconstruction --test structure_runtime_goal_requirements
cargo test -p domain --test structure_goal_result
cargo test -p transport --test structure_goal_result
```

前三个 target 分别包含 5、2、2 项。范围取消回归在真实 RAW 首次读取后提交取消，
检查取消读取仅消费首个 128 字节，先前完成的同来源证明仍有效。
运行回归使用实际原生适配器、持久化意图和 receipt。
资源等待回归分别覆盖同 RAW 范围和同 catalog namespace，B 完成后取消 A，
在仍保留 CPU 许可期间验证 A 结束、读取许可释放和 B 完整结果保留。
原生处理回归包含同来源两个独立 namespace 的定向场景：实际损坏 wtmp 产生不完整解析结果，
显式选择的两个 namespace 仍由实际 catalog 读取建立完整结果。

相关仓储和应用控制回归为 `structure_run_control_repo` 与
`structure_run_control_service`。本模块不更改原始验收编号及其条件。
