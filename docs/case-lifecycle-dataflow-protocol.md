# 案件生命周期统一数据流协议与开发方案

> 版本：1.8
> 日期：2026-12-11
> 代码基线：`3f9d76f58`、`3232c27d7`、`35a270872`、`cadce5915`、`c9a69c06d`、`9568be128`、`ac967bd5c`、`a21a1280d`、`5899c6e8a`
> 依据文档：《Meow Protobuf 选型与数据流协议修订评审》0.3、《Meow 案件生命周期统一数据流协议评审修订稿》0.2、能力封装评审
> 编写方式：代码核对、受影响模块的 Nextest 并行验证与前端真实二进制验证；阶段六通过验收
> 模块封装实施：M1—M6 主体已提交；M5/M6 全量回归验收执行中，失败项目通过后重新执行全量；主体提交 `826c5bf38`、`482c71256`、`1112c7009`、`442a58d21`、`5bdb18a`

## 1. 决策与范围

本方案把两份评审的结论合并为一条路线。两份文档在 Protobuf 上结论相反，本方案按用户指示采用 Protobuf，同时保留 0.2 版对校验成本的修正结论。

最终决策：

| 议题 | 决策 |
|---|---|
| 跨语言数据约定 | Protobuf v3 作为唯一来源 |
| Rust 生成与运行时 | Prost |
| TypeScript 生成与运行时 | Protobuf-ES |
| Schema 管理与兼容检查 | Buf |
| Tauri 控制消息 | Protobuf Binary 加 Tauri Raw IPC |
| Tauri 文件字节传输 | Protobuf Binary 加 Tauri Raw IPC |
| Tauri 任务与状态事件 | 生成的 Protobuf 消息通过现有 Raw Channel 发送 |
| MCP | 保持 JSON-RPC，内部用生成的 Protobuf 类型映射 |
| 插件 ABI | 本轮不改 |
| Rust 进程内调用 | 直接传递 Rust 类型，不编解码 |
| 压缩 | 独立实验，默认关闭 |

两条必须同时成立的原则：

- 数据语义统一、生命周期统一、资源管理统一；物理编码按边界选择。
- 高频读取路径不承担完整一致性校验；完整校验只出现在阶段边界。

第三项架构原则是能力封装：

> 每个业务能力拥有明确的公开接口和内部实现边界。调用方只依赖能力契约，不依赖实现模块。模块内部根据性能、资源生命周期和实现复杂度组织代码，不把内部实现细节扩散至其他能力。

旧实现与旧 JSON 传输在对应阶段直接删除，不保留双轨适配、兼容别名或静默回退。

桌面的迁移范围包含请求、响应、错误与事件。MCP 的标准 JSON-RPC 外层、案件内的持久化 JSON 及独立插件 ABI 按各自边界管理。

开发期间直接采用目标接口，同步修改全部调用方。尚未迁移的模块不能成为保留旧签名、旧类型或重复路径的理由。阶段验收针对修改后的完整调用链。

本方案覆盖的案件生命周期阶段与入口：

| 阶段 | 主要入口 |
|---|---|
| 开案与来源登记 | `crates/app-services/src/case_service`、`crates/import-core/src/import_pipeline/source_publication.rs` |
| 目录发布 | `crates/source-kernel/src/source_db/fjall_projection.rs` |
| 分析执行 | `crates/structure-runtime/src/structure_runtime/native_processing/execute.rs` |
| 制品与时间线 | `crates/app-services/src/artifact_service`、`crates/app-services/src/timeline_service` |
| 搜索 | `crates/app-services/src/search_service` |
| 预览与提取 | `crates/evidence-access/src/file_service` |
| 挂载与仿真 | `crates/source-reconstruction/src/mount_service`、`apps/desktop/src-tauri/src/emulation_registry` |
| 嵌套来源 | `crates/app-services/src/nested_evidence_service` |
| 图谱 | `crates/app-services/src/infrastructure_graph_service` |
| 报告与导出 | `crates/app-services/src/report` |
| MCP | `crates/app-services/src/mcp_host_service`、`apps/desktop/src-tauri/src/mcp_host` |

## 2. 现状与必须保留的构件

仓库已经具备完整的版本身份体系，协议只做组合与传递，不新建平行体系。

| 构件 | 位置 | 职责 |
|---|---|---|
| `SourceRevisionRef` | `crates/domain/src/structure/identity.rs:37` | 案件、来源、修订三元组 |
| `SourceCaptureRef` | `crates/domain/src/structure/view.rs:10` | 修订加采集标识 |
| `GenerationRef` | `crates/domain/src/evidence_lineage/generation.rs:10` | 修订加发布代次 |
| `EvidenceRef` | `crates/domain/src/evidence_lineage/evidence_ref.rs:8` | 文件、制品、时间线、回执等引用 |
| `SourceReadScope` | `crates/source-kernel/src/source_runtime/read_scope.rs:28` | 修订、依赖、指纹、代次、读取租约 |
| `SnapshotAnalysisReceipt` | `crates/domain/src/structure/snapshot_receipt.rs:9` | 分析输入、能力、代次、范围指纹与输出摘要 |
| `AnalysisResultRef` | `crates/persistence-source/src/analysis_results.rs:29` | 回执、输出摘要、代次名称 |
| `SearchProjectionMarker` | `crates/persistence-source/src/runtime/search_marker.rs:7` | 索引输入修订与索引代次 |
| `RevisionReadLease` | `crates/domain/src/structure/revocation.rs:14` | 进程内撤销纪元 |

职责边界：

- `SourceReadScope` 是服务端运行时对象，客户端不持有，也不重建。
- `SourceBinding` 是从 `SourceReadScope` 派生的不可变快照，供传输与比对。
- `EvidenceRef` 表示具体证据对象，不替代来源修订。
- `SnapshotAnalysisReceipt` 记录一次分析执行，不充当普通读取会话的替代品。

## 3. 分层结构

```mermaid
flowchart TB
  A[证据身份与一致性层<br/>SourceBinding / EvidenceRef / Receipt]
  B[数据流生命周期层<br/>Session / ReadScope / Lease / Cancel / Budget]
  C[物理传输层<br/>Protobuf Binary / Raw IPC / MCP JSON-RPC]
  A --> B
  B --> C
```

调用关系固定为：

```mermaid
flowchart LR
  UI[前端 / MCP 客户端] --> IPC[IPC 边界<br/>Protobuf 编解码与消息校验]
  IPC --> CAP[应用能力接口<br/>业务请求 / 业务结果 / 生命周期操作]
  CAP --> IMPL[内部实现<br/>Planner / Pipeline / Repository / Cache]
  CAP --> RES[资源所有者<br/>ReadScope / PreviewSession / MountSession]
  IMPL --> RES
```

三层各自解决一个问题：

- 身份层回答“读的是哪一版”。
- 生命周期层回答“会话如何建立、续读、取消与回收”。
- 传输层回答“字节如何过边界”。

Protobuf 编解码和生成的消息类型只出现在 `transport` 与 IPC 边界。应用能力接口使用业务类型，基础设施使用内部类型。`app-services` 不承担全后端统一的 Protobuf 适配职责。

业务错误分类由 `domain::error::{ErrorCategory, ServiceErrorCategory}` 定义，具体能力保留类型错误；`transport` 负责转换边界错误。业务分页统一返回 `domain::QueryPage<T>`，游标编码和范围检查由 `infrastructure::paging` 提供。

错误类型直接提供 category、code、恢复属性和安全提示；错误消息仅用于日志与展示。协议适配不会根据消息文字推断类别或重新导入建议。

导入的 `native_catalog_service` 提供目录构建、发布结果查询、真实进度与 profiling 接口；`import_pipeline`、`parallel_enum`、`staging` 和内部调度模块保持私有。Runtime 扩展使用 `BindingContext` 的只读匹配操作、`CapabilityEntry` 和明确的活动输入输出；`Frontier`、`CapabilityIndex`、worker 和 DAG 状态由 Runtime 管理。

来源存储由 `persistence-source` 管理：`control` 负责来源身份与代次绑定，`runtime` 负责实际连接和存活句柄，记录操作由对应仓储拥有。`publication::generation::publish_generation` 完成同一次验证、seal、SyncAll 与发布；外部业务保留进度和类型错误转换，不重复扫描或重新组合存储步骤。

`app-services::result_query` 是制品和时间线共享的私有结果身份实现。查询身份持有实际 generation 句柄和修订读取许可；同一页复用确认元数据，数据库版本变化时重新验证，逐条结果生成不增加确认回执查询。

NTFS、图片元数据和图片统计报告的 Protobuf 转换位于桌面的 `commands/file_commands/preview/codec`。Tauri 命令与桌面 MCP 使用相同转换；`transport` 直接消费业务模型，不依赖文件系统或图片解析器。

### 案件归属与异步执行

- 案件内请求携带 `case_id`；完整证据引用已经包含案件身份的入口直接验证该引用。全局状态查询与明确改变案件的打开、创建操作按各自语义处理。
- 命令在进入 Future 或工作队列之前，通过 `require_case` 捕获 `ActiveCaseSnapshot`。工作线程接收该快照及其已有 `CaseAccess`，不从活动案件重新选择请求归属。
- `run_bound_case_read_command` 使用只读连接执行已经绑定的查询。写入入口持有同一访问凭证直到操作结束；不通过可选案件查询返回空集合来表示归属变化。
- 关闭案件、删除来源等需要案件写访问的操作，入口捕获 `ActiveCaseIdentity`，取得写访问后比较案件与 `session_id`。读取凭证不得跨越升级为写访问的等待过程。
- 前端查询键中的案件身份与请求消息中的身份来自同一份当前案件结果。来源修订在查询键中使用精确十进制字符串。
- 分析查询请求携带已确认的 `ReceiptRef`；查询键同时包含来源修订和回执标识。后端按回执固定已发布代次，同一请求只捕获一个读取快照；代次已回收时返回 `ANALYSIS_RESULT_RETIRED`。
- `AppState` 的活动案件、连接池和资源字段由 `state` 私有管理。`state::case_access` 提供绑定访问，`state::case_lifecycle` 负责创建、打开、关闭、案件删除与来源删除。命令只完成协议适配和能力调用。
- 案件切换、关闭与删除等待任务和会话结束，调用现有逻辑挂载、物理挂载与仿真清理；清理失败返回原错误，成功事件在生命周期操作完成后发送。
- 生命周期串行所有权覆盖异步等待与 blocking worker；取消任务与等待已有案件凭证释放同时执行。等待 Future 取消后，工作线程保有原所有权直到结束，同 session 的任务准入恢复。重复打开当前 root 保留原 session 和后台工作。
- EvidenceTask 准备对象保存完整请求、来源身份和案件目录，字段私有。执行与完成消费同一准备对象；完成时核对持久化请求及输入，成功结果在原 scope 许可内验证，任务与 Job 终态使用同一案件事务。
- 摘要完成与结果复用共同核对已有摘要仓储中的来源、文件、分区、范围、算法、输入指纹、结果值与字节长度；不会增加证据文件读取或重新计算摘要。成功结果被发布校验拒绝时，原准备输入参与失败终态事务。
- 分析摘要先用回执解析一次发布代次，再在该代次的同一快照内完成计数和记录读取；后续分页携带同一回执。
- `AnalysisResultRead` 显式持有该代次的句柄和唯一 `SourceReadSnapshot`。摘要、分页和摘要缓存通过 `AnalysisQuerySource` 接收读取资源，`ArtifactRepo::from_snapshot` 使用请求所属的 Store 和快照；连接对象转移所有权不影响读取身份。
- 涉及候选文件、目录统计或物理文件内容的摘要，通过来源数据库只读事务固定目录入口，并验证当前来源修订、目录身份和物理文件范围。修订或目录已经改变时返回 `ANALYSIS_RESULT_RETIRED`；保留代次中的历史制品分页继续使用其固定快照。
- 摘要响应携带实际读取的 `ReceiptRef`。制品行的 `AnalysisRecordIdentity` 包含 `EvidenceRef` 与 `ResultOrigin`，记录代次使用 `source-query-generation-v1`，绑定物理代次、集合名称和固定快照中的记录修订号；修订号必须与确认清单一致。Linux 摘要缓存中的行在同一读取上下文内补入身份。
- 前端异步上下文包含结果回执、代次身份及十进制来源修订号。结果更新后，前一上下文中的异步操作不能更新当前页面。
- 摘要和插件分页收到 `ANALYSIS_RESULT_RETIRED` 后，刷新所属案件的能力矩阵，从发布结果取得查询身份。
- 来源读取会话的元数据缓存同时限制条目和字节，使用共享 `lru` 管理访问顺序。JSON 字符串、数组、分区身份及路径计入分配容量；超出单个缓存额度的条目不保留。Session 预留包含原生与派生文件系统两组缓存、CephFS 读取器及定位元数据；不透明读取器内部状态采用资源估计，预留量不代表进程 RSS 上限。
- Rust 测试用例、测试 fixture 和测试专用辅助方法位于所属 package 的物理 `tests/`；生产源码只登记私有测试模块入口。

## 4. Protobuf Schema 设计

### 4.1 目录与生成位置

```text
proto/
└── meow/
    ├── common/v1/{identity.proto,error.proto}
    ├── evidence/v1/{binding.proto,reference.proto}
    ├── viewer/v1/viewer.proto
    ├── structure/v1/{import.proto,capability.proto,run.proto}
    ├── search/v1/search.proto
    └── artifacts/v1/artifacts.proto
```

生成目标：

- Rust：`crates/transport/src/proto/`，按 proto 包分文件，作为普通模块声明。
- TypeScript：`frontend/src/gen/proto/`，Protobuf-ES 的 `target=ts`。

仓库守卫的硬约束决定生成方式：

- `scripts/lib/RustGuard.Common.ps1:492` 禁止生产代码使用 `#[path]`。
- `scripts/lib/RustGuard.Common.ps1:495` 禁止生产代码使用 `include!`。
- `scripts/check-module-size.ps1:889` 明确不允许按 `generated` 目录名豁免。

因此生成代码必须是真实的 `.rs` 文件，用常规 `mod` 声明，并接受模块体积与函数体积检查。`protoc-gen-prost` 的输出文件名为 `meow.common.v1.rs`、`meow.evidence.v1.rs` 等形式；生成脚本将它们移动到对应的嵌套模块路径，生成配置与生成目标不混用同一个目录。对应做法：

1. proto 包按业务边界切小，单个生成文件控制在 500 行以内。
2. 超出时优先继续拆分 proto 文件，不使用豁免。
3. 只有 501 至 800 行且无法继续拆分时，才在 `scripts/baselines/rust-module-size-exceptions.csv` 增加带 owner、reason、expires 的临时条目。

生成代码提交到 Git。普通 `cargo build` 不要求本机安装 protoc，也不连接远程生成服务。

`proto/toolchain.json` 固定 `protoc-gen-prost` 为 `0.5.0`。`buf.gen.yaml` 使用 `flat_output_dir=true`，并通过完整消息字段路径为大型 `oneof` 成员配置 `boxed`。Rust 生成消息与领域活动计划使用单一所有权的 `Box`，转换只移动原有字段；Protobuf 字段编号、二进制编码、TypeScript 类型及 ProtoJSON 表示保持一致。普通 Rust 调用直接传递领域值，不增加编解码。

装箱配置与生成结果一同提交，使用 `scripts/generate-proto.ps1 -Check` 验证。新增消息接受正常 Clippy 检查；大型成员的布局调整在生成配置中表达。

### 4.2 核心消息

`proto/meow/common/v1/identity.proto` 持有修订与采集身份，`proto/meow/evidence/v1/binding.proto` 引用它们：

```protobuf
syntax = "proto3";

package meow.common.v1;

message SourceRevisionRef {
  string case_id = 1;
  string source_id = 2;
  uint64 revision = 3;
}

message SourceCaptureRef {
  SourceRevisionRef source = 1;
  string acquisition_id = 2;
}

// meow.evidence.v1
message EvidenceBinding {
  meow.common.v1.SourceCaptureRef capture = 1;
  bytes scope_fingerprint = 2;
  string generation_identity = 3;
  repeated meow.common.v1.SourceRevisionRef dependencies = 4;
}
```

设计要点：

- `scope_fingerprint` 使用原始 32 字节，避免十六进制文本在传输中翻倍。
- `dependencies` 由服务端规范排序去重，客户端不得自行构造并当作可信输入。
- 领域层不依赖 Prost，`SourceBinding` 仍是 Rust 类型，由适配函数转换。
- `SourceCaptureRef.acquisition_id` 必须来自修订记录，修订号不能替代采集标识。

### 4.3 Viewer 消息

`proto/meow/viewer/v1/viewer.proto`：

```protobuf
syntax = "proto3";

package meow.viewer.v1;

import "meow/common/v1/error.proto";
import "meow/common/v1/identity.proto";
import "meow/evidence/v1/binding.proto";

enum FilePreviewKind {
  FILE_PREVIEW_KIND_UNSPECIFIED = 0;
  FILE_PREVIEW_KIND_IMAGE = 1;
  FILE_PREVIEW_KIND_VIDEO = 2;
  FILE_PREVIEW_KIND_AUDIO = 3;
  FILE_PREVIEW_KIND_DOCUMENT = 4;
  FILE_PREVIEW_KIND_IMAGE_METADATA_ONLY = 5;
}

message OpenFileHandleRequest {
  string file_id = 1;
  optional meow.evidence.v1.EvidenceBinding expected_binding = 2;
}

message FileHandle {
  string handle_id = 1;
  uint64 size = 2;
  optional string mime = 3;
  optional FilePreviewKind preview_kind = 4;
  meow.evidence.v1.EvidenceBinding binding = 5;
}

message OpenFileHandleResponse {
  oneof result {
    FileHandle value = 1;
    meow.common.v1.RpcError error = 2;
  }
}

message ReadFileRangeRequest {
  string handle_id = 1;
  uint64 offset = 2;
  uint32 length = 3;
}

message FileRange {
  uint64 offset = 1;
  bytes data = 2;
  bool eof = 3;
  meow.common.v1.SourceRevisionRef source_revision = 4;
}

message ReadFileRangeResponse {
  oneof result {
    FileRange value = 1;
    meow.common.v1.RpcError error = 2;
  }
}

message CloseFileHandleRequest {
  string handle_id = 1;
}

message CloseFileHandleResult {
  bool closed = 1;
}

message CloseFileHandleResponse {
  oneof result {
    CloseFileHandleResult value = 1;
    meow.common.v1.RpcError error = 2;
  }
}
```

与现有 `ViewerRangeResponseDto` 的差别：

- `raw_bytes` 改为 `bytes`，前端得到 `Uint8Array`。
- 去掉 `bytes_read`，由 `data` 长度得到。
- 会话建立时返回绑定，后续读取只带会话标识。
- 读取响应回传 `source_revision`，便于前端核对会话未切换版本。

### 4.4 错误与枚举约定

```protobuf
syntax = "proto3";

package meow.common.v1;

enum ErrorCategory {
  ERROR_CATEGORY_UNSPECIFIED = 0;
  ERROR_CATEGORY_VALIDATION = 1;
  ERROR_CATEGORY_UNSUPPORTED = 2;
  ERROR_CATEGORY_IO = 3;
  ERROR_CATEGORY_PARSER = 4;
  ERROR_CATEGORY_SECURITY = 5;
  ERROR_CATEGORY_EXTERNAL = 6;
  ERROR_CATEGORY_TIMEOUT = 7;
  ERROR_CATEGORY_CANCELLED = 8;
  ERROR_CATEGORY_INTERNAL = 9;
}

message RpcError {
  ErrorCategory category = 1;
  string code = 2;
  string message = 3;
  bool retryable = 4;
}
```

枚举取值与 `crates/transport/src/errors.rs:38` 的九个现有分类一一对应，不新增分类。

### 4.5 字段类型规则

| 业务含义 | Protobuf | TypeScript |
|---|---|---|
| 32 位计数 | `uint32` | `number` |
| 64 位偏移、修订 | `uint64` | `bigint` |
| 原始字节 | `bytes` | `Uint8Array` |
| 文本 | `string` | `string` |
| 可选标量 | `optional` | 带存在性语义 |
| 多态结构 | `oneof` | 判别联合 |

64 位整数在 TypeScript 侧保持 `bigint`，不转 `number`。

### 4.6 兼容规则

1. 字段编号发布后不再重新分配。
2. 删除字段用 `reserved` 保留编号与名称。
3. 不改变字段的 wire type。
4. 枚举 0 值固定为 `UNSPECIFIED`。
5. 不使用 `required`。
6. 不使用 `google.protobuf.Any` 逃避类型设计。
7. 重大不兼容变更使用新包版本，例如 `meow.viewer.v2`。

每次 Schema 修改执行：

```bash
buf lint
buf generate
```

## 5. 证据版本绑定协议

### 5.1 领域类型

新增 `crates/domain/src/structure/binding.rs`：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceBinding {
    pub capture: SourceCaptureRef,
    pub scope_fingerprint: String,
    pub generation_identity: String,
    pub dependencies: Vec<SourceRevisionRef>,
}

impl SourceBinding {
    pub fn new(
        capture: SourceCaptureRef,
        scope_fingerprint: impl Into<String>,
        generation_identity: impl Into<String>,
        dependencies: Vec<SourceRevisionRef>,
    ) -> Result<Self, ViewModelError>;

    pub fn validate(&self) -> Result<(), ViewModelError>;
}
```

范围派生放在 `source-kernel`，采集身份在建立范围时从修订记录读取并保存在范围内部：

```rust
// crates/source-kernel/src/source_runtime/read_scope/binding.rs
pub fn binding_for_scope(scope: &SourceReadScope) -> Result<SourceBinding, SourceInvalidated>;
```

校验规则：

- `capture.validate()` 通过。
- `scope_fingerprint` 为 64 位小写十六进制。
- `generation_identity` 非空。
- `dependencies` 已排序去重，且包含 `capture.source`。

排序键与 `SnapshotAnalysisReceipt::new` 一致，`crates/domain/src/structure/snapshot_receipt.rs:38` 至 `:39`。

### 5.2 传输类型

Protobuf 消息 `meow.evidence.v1.EvidenceBinding` 是传输形态。转换函数属于 `transport` 的边界适配模块，能力层只使用 `SourceBinding`：

```rust
// crates/transport/src/binding.rs
pub fn to_proto(binding: &SourceBinding) -> proto::meow::evidence::v1::EvidenceBinding;

pub fn from_proto(value: &proto::meow::evidence::v1::EvidenceBinding)
    -> Result<SourceBinding, BindingError>;
```

范围比对属于 `source-kernel`，不需要 `transport` 错误实现：

```rust
// crates/source-kernel/src/source_runtime/read_scope/binding.rs
#[derive(Debug, thiserror::Error)]
pub enum BindingError {
    #[error("evidence binding does not match the current source scope")]
    Changed,
    #[error("evidence binding is invalid: {0}")]
    Invalid(String),
}

pub fn require_match(
    scope: &SourceReadScope,
    expected: Option<&SourceBinding>,
) -> Result<(), BindingError>;
```

桌面与 MCP 边界把 `BindingError` 映射到 `ErrorCategory::Validation`，错误码 `EVIDENCE_BINDING_CHANGED`。领域层不返回此错误，基础设施不依赖 `transport` 实现该错误。

### 5.3 校验级别

现有 `validate_epoch()` 并不轻量：它会调用 `PhysicalScope::validate()`，对每个已绑定文件重新读取文件身份，`crates/source-kernel/src/source_runtime/read_scope.rs:227` 至 `:233`，`crates/source-kernel/src/source_runtime/read_scope/physical.rs:76`。

使用职责明确的入口，并直接迁移调用方：

| 入口 | 工作 | 使用位置 |
|---|---|---|
| `validate_lease()` | 只检查撤销纪元与已发现的失效标志 | 已有完整范围保护的内部 `Read::read` |
| `validate_cached()` | 检查两个数据库版本，复核物理身份与代次文件；数据库变化时重新查询对应身份 | 逻辑块、缓存返回与直接交付的流式读取边界 |
| `validate_physical()` | 绑定物理文件身份 | 物理读取边界 |
| `validate_full()` | 快照、代次身份、物理身份全部核对 | 会话建立、发布、导出封存 |

`validate_epoch()` 保留提交回调需要的物理身份与租约验证语义。新增接口不替换该回调的验证。原 `validate()` 调用方直接改用职责对应的接口，删除原方法。

`validate_cached()` 必须同时观察两个连接：

- `Scope.database.connection` 的案件数据库 `data_version`。
- `Generation.control` 的来源控制数据库 `data_version`。

两个连接各自持有自己的版本值，不互相替代。

### 5.4 协议规则

**规则一：读取入口声明绑定。**
会话型入口允许客户端提交预期绑定；服务端解析实际绑定并比对，实际绑定保存在会话中。后续请求只带会话标识，若附带绑定则仅用于比对，不能覆盖会话绑定。

**规则二：无状态查询返回实际绑定。**
请求可带预期绑定；响应必须返回实际绑定；不一致返回 `EVIDENCE_BINDING_CHANGED`。

**规则三：多来源结果不重复传输指纹。**
搜索、图谱等跨来源结果按来源返回一次绑定，条目只保留来源标识与修订。

**规则四：分页游标按来源记录修订。**
任一来源修订变化，旧游标失效，不迁移到新版本。

**规则五：导出绑定回执。**
正式报告始终选择已确认的 `ReceiptRef`。请求未指定回执时，在导出开始时从能力的已发布结果解析并固定每个来源的回执。核对成功活动关联后，调用 `read_analysis_result` 验证结果与回执，再按 `NativeProcessingResult.manifest.generation` 打开制品代次。`AnalysisResultRef.generation_name` 保持 `analysis-results/<receipt-id>` 的结果存储语义。报告记录实际来源修订、回执、制品代次与记录摘要，封存事务内复核原输入；结果尚未确认或所选代次不可用时返回错误。

**规则六：派生来源提交已解析输入。**
嵌套来源、LVM、组合仿真登记依赖时传入已打开的父级修订，登记函数内部保留 `require_current` 复核，删除重复的当前修订查询。

## 6. 数据流生命周期协议

### 6.1 会话模型

会话继续使用不透明的 `handle_id`，不新增同义的 `session_id`。

```text
handle_id
  ├── SourceReadScope
  ├── SourceBinding
  ├── Prepared reader
  ├── Resource permit
  ├── Last used
  └── Cancellation state
```

会话语义：

| 语义 | 要求 |
|---|---|
| 建立 | 解析并固定绑定，执行 `validate_full()` |
| 读取 | 使用会话持有的范围，不重新查询当前来源 |
| 分块 | 以原始字节偏移为准，块大小受上限约束 |
| 取消 | 幂等，停止后续块，不发布未校验的部分数据 |
| 失效 | 来源修订或代次变化后拒绝继续读取 |
| 关闭 | 显式关闭、闲置超时、案件关闭、来源撤销统一回收 |
| 资源 | 限制会话数、单块长度、并发与缓冲占用 |

资源所有者对外只暴露操作，不暴露可拼接的内部状态：

| 能力 | 所有者 | 外部可见操作 |
|---|---|---|
| 文件预览 | `PreviewRuntimeRegistry` 与 `PreviewSession` | 打开、读取、关闭、超时回收 |
| 证据读取 | `SourceReadScope` | 获取绑定、校验、包装读取器、事务围栏 |
| 导入 | `ImportService` | 提交、取消、查询任务 |
| 挂载与仿真 | `MountService`、`EmulationService` | 准备、启动、查询、释放 |
| 后台执行 | `StructureRunCapabilityPort` | 绑定运行资源、提交活动、发布结果 |

`PreviewSessionLease` 负责一次操作期间的资源借用，`PreviewScopeToken` 负责一次打开过程的所有权。调用方不得自行保存这些租约来构造跨会话读取路径。

桌面 `AppState` 持有服务实例和生命周期组合，不让命令处理器直接组合读取范围、缓存、读取器与发布租约。

### 6.2 取消与错误码

| 错误码 | 含义 |
|---|---|
| `EVIDENCE_BINDING_CHANGED` | 绑定与预期不一致 |
| `EVIDENCE_SESSION_EXPIRED` | 会话已过期 |
| `EVIDENCE_SESSION_CLOSED` | 会话已关闭 |
| `EVIDENCE_RANGE_INVALID` | 偏移或长度不合法 |
| `EVIDENCE_READ_CANCELLED` | 读取被取消 |
| `EVIDENCE_RESOURCE_LIMIT` | 资源预算不足 |
| `EVIDENCE_INTEGRITY_MISMATCH` | 长度或摘要不一致 |

失效时不自动切换到当前最新来源，也不无提示重建不同版本的会话。

### 6.3 传输边界

| 边界 | 控制信息 | 字节数据 |
|---|---|---|
| Tauri 桌面 IPC | Protobuf Binary | Raw IPC |
| MCP | JSON-RPC | Base64 |
| Rust 进程内 | 类型化结构 | `Read`、`Write`、`Vec<u8>` |

Tauri 2.11.3 的实际类型已在本地源码确认：

- `InvokeBody::Raw(Vec<u8>)`，`tauri-2.11.3/src/ipc/mod.rs:59`。
- `InvokeResponseBody::Raw(Vec<u8>)`，同文件 `:99`。
- `Response::new(impl Into<InvokeResponseBody>)`，同文件 `:202`。
- `Channel<TSend = InvokeResponseBody>`，`tauri-2.11.3/src/ipc/channel.rs:49`。

## 7. 各边界改动设计

### 7.1 能力接口与模块可见性

`app-services` 对桌面和 MCP 提供能力入口。每个入口只导出业务操作、业务类型、错误与必要的生命周期句柄，不通过 `pub use other_crate::*` 暴露整个内部实现。

导入能力采用下面的公开接口。它覆盖提交、取消和查询，内部协调现有的预检、证据集计划、调度、执行和发布：

```rust
// crates/app-services/src/import/service.rs
pub struct ImportService;

impl ImportService {
    pub fn new() -> Self;

    pub fn submit(
        &self,
        active: &ActiveCase,
        request: ImportRequest,
    ) -> Result<ImportTask, ImportError>;

    pub fn start(
        &self,
        active: &ActiveCase,
        request: ImportRequest,
        tasks: &TaskManager,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference, ImportError>;

    pub fn cancel(
        &self,
        connection: &rusqlite::Connection,
        case_id: &CaseId,
        job_id: &JobId,
    ) -> Result<bool, ImportError>;

    pub fn status(
        &self,
        connection: &rusqlite::Connection,
        case_id: &CaseId,
        job_id: &JobId,
    ) -> Result<RunState, ImportError>;
}
```

`ImportRequest` 是能力层的业务输入，`transport::commands::ImportDataSourceRequest` 只负责 IPC。`planner`、`submission` 保持私有模块；`app-services/src/import/mod.rs` 只导出 `ImportService`、请求、结果与错误。

桌面导入命令只解码请求、取得案件访问凭证、组装运行时能力端口并调用 `ImportService::start`。取消令牌、任务作用域、连接重开和后台运行对象由运行控制入口创建。

### 7.1.1 统一运行登记

普通导入、交互重试和后处理提交共用同一个登记实现：

```rust
// crates/structure-runtime/src/structure_run_control_service/schedule.rs
pub struct OwnedRunSchedule<'case> {
    pub connection: &'case rusqlite::Connection,
    pub case_root: &'case Path,
    pub owner: &'case RunOwner,
    pub job: &'case JobId,
    pub capabilities: Arc<dyn RuntimeCapabilityPort>,
    pub dispatch: RunTaskDispatch,
}

pub enum RunTaskDispatch {
    Immediate { scope: TaskScope },
    Queued { scope: TaskScope, priority: TaskPriority },
}

pub struct RunScheduleResult {
    pub reference: RunReference,
    pub registered: bool,
}
```

`schedule_owned` 先校验运行、attempt、Job 归属与 `Queued` 状态，再调用现有 `spawn_scoped` 或 `spawn_scoped_parallel`。任务编号仍为 Job ID，来源范围仍按 `(case, source)` 串行，后处理 family 前缀继续使用 `structure-processing|case|source|kind`。登记失败在同一 `Immediate` 事务内把运行转为 `Interrupted` 并失败原 Job；随后发布结果并发送 `Finished(Interrupted)`。

运行生命周期通过 `RuntimeCapabilityPort` 通知：

```rust
pub enum RunTaskPhase {
    Queued,
    Started,
    Finished(RunState),
}
```

应用适配层把三个状态映射到既有 `ApplicationEvent::Job`，桌面事件桥再转换为现有 Job 事件。运行控制不保存第二套 Job 名称、进度或前端 DTO。

证据访问入口：

```rust
// crates/app-services/src/evidence/service.rs
pub struct EvidenceService {
    preview: Arc<PreviewRuntimeRegistry>,
    bitlocker: Arc<BitLockerUnlockRegistry>,
}

impl EvidenceService {
    pub fn open(&self, context: &CaseContext, file: &FileRef) -> Result<PreviewHandle, EvidenceError>;
    pub fn read(&self, context: &CaseContext, handle: &PreviewHandle, range: ByteRange) -> Result<EvidenceBytes, EvidenceError>;
    pub fn close(&self, context: &CaseContext, handle: &PreviewHandle) -> Result<(), EvidenceError>;
}
```

`PreviewHandle` 是不透明标识，不暴露 `SourceReadScope`、文件系统缓存、数据库连接或准备读取器。读取器、租约和发布围栏继续由 `source-kernel` 与 `evidence-access` 持有。

需要退出的转发与泄漏点：

| 位置 | 修订 |
|---|---|
| `crates/app-services/src/lib.rs` | 删除 `pub use source_kernel::{...}` 的全局转发；按能力导出 |
| `crates/app-services/src/import_pipeline.rs` | 删除整个 `pub use ::import_core::import_pipeline::*` 文件，调用方改用 `ImportService` |
| `crates/app-services/src/import_scheduler.rs` | 删除转发文件，调度操作归入导入能力 |
| `crates/app-services/src/file_service.rs` | 删除转发文件，调用方改用证据能力 |
| `crates/app-services/src/source_runtime/mod.rs` | 删除跨 Crate 的运行时转发，资源类型只在拥有方公开 |
| `crates/app-services/src/mount_service.rs` | 删除转发文件，调用方改用挂载能力 |
| `crates/import-core/src/lib.rs` | 导入执行内部模块改为 `pub(crate)`；跨 Crate 的原生目录、原生处理、时间线投影等独立能力保留窄入口 |
| `crates/source-kernel/src/lib.rs` | `source_runtime` 保留读取范围、发布租约和资源预算；`source_db`、`storage_runtime` 等先建立存储能力入口，再收紧具体实现 |
| `crates/source-reconstruction/src/lib.rs` | `cluster_service` 与 `mount_service` 保留能力接口，其内部预检、介质、缓存和目录实现收紧 |
| `crates/structure-runtime/src/lib.rs` | 对外只暴露运行控制、查询和能力端口，执行器内部保持私有 |

公开类型的判断标准是调用方是否需要完成业务操作。调用方只需传值时保留类型，不需要了解内部协作时隐藏模块。`pub(crate)` 优先于 `pub`，`pub(super)` 优先于 `pub(crate)`。

当前 `analysis-core`、`ceph-reconstruction` 等直接调用 `source_kernel::source_db` 的函数。它们是后续需要迁移的依赖，不能将相关模块直接改成私有后让编译错误决定边界。先按实际调用点建立存储读取能力入口，再删除直接路径。

不新增 `Facade`、`Manager`、`Provider` 三层转发结构。只有承担业务校验、资源所有权或生命周期操作的入口才保留；只有一行 `pub use` 的转发文件删除。普通纯函数继续使用函数，不强制包装为对象或 Trait。

### 7.2 Tauri Viewer

现有命令名称保持业务含义，请求与响应统一使用二进制：

```rust
#[tauri::command(async)]
pub fn read_file_range(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> impl std::future::Future<Output = tauri::ipc::Response> + Send + 'static;
```

实现要点：

- 只接受 `InvokeBody::Raw`，其他形态返回 `EVIDENCE_RANGE_INVALID`。
- 解码为拥有所有权的请求结构后再进入 `spawn_blocking`。
- 请求体大小、`handle_id`、偏移与长度全部校验。
- 通过 `EvidenceService` 使用 `PreviewRuntimeRegistry`，不让命令处理器直接拼装预览运行资源。
- 不在命令层重写读取逻辑。

命令模块行数上限为 200。`viewer/codec.rs` 验证 Raw 请求并解码，`transport::viewer` 完成消息转换与错误编码。命令同步取得拥有所有权的请求和应用句柄，再返回独立的 Future；`#[tauri::command(async)]` 负责调度。所有业务错误进入 Protobuf `oneof`，Future 直接返回 Raw `Response`。

前端调用：

```typescript
const response = await apiClient.requestProto(
  COMMANDS.files.READ_FILE_RANGE,
  ReadFileRangeRequestSchema,
  { handleId, offset, length },
  ReadFileRangeResponseSchema,
);
```

`frontend/src/types/viewer.ts` 的 `rawBytes: number[]` 改为 `Uint8Array`，`frontend/src/hooks/use-hex-viewer-model.ts` 与 `frontend/src/components/viewers/hex-viewer-model.ts` 同步改为按视图读取。

### 7.3 MCP 分块读

`crates/app-services/src/mcp_host_service/read_file.rs:29` 当前每次调用新建会话，`ReadSession::drop` 立即关闭，`:13` 至 `:24`。

改为复用现有注册表：

- 首次读取用 `fileId` 建立会话，响应返回 `handleId` 与 `sourceRevision`。
- 后续读取用 `handleId`、`offset`、`length`。
- 新增轻量工具 `forensics.close_file` 调用现有 `close_preview_session_for_case`。
- 闲置超时与容量上限沿用 `crates/evidence-access/src/file_service/preview_runtime/registry.rs:25` 至 `:26`。

`proto/meow/mcp/v1/files.proto` 是文件工具唯一消息来源：

| 消息 | 字段 |
|---|---|
| `ReadFileRequest` | `target` 为 `file_id` 或 `handle_id`；`offset:uint64`；可选 `length:uint32`、`encoding:FileEncoding`、`expected_binding:EvidenceBinding` |
| `FileChunk` | `file_id`、`handle_id`、完整 `source_revision`、`size`、`offset`、`bytes_read`、`next_offset`、`eof`、互斥的 `text` 或 `data:bytes`、原始 32 字节 `chunk_sha256`、可选 `binding` |
| `CloseFileRequest` | `handle_id` |
| `CloseFileResponse` | `closed` |

`target` 必须选择一个成员；长度缺省为 64 KiB，显式零值或超过 64 KiB 直接拒绝。编码缺省为 `Auto`；显式 `Unspecified` 或未知枚举直接拒绝。`expected_binding` 仅用于根据文件 ID 明确重新打开，续读请求只使用已建立会话。完整绑定仅首次返回，后续每块保留来源修订和原始字节摘要。

MCP 保持 JSON-RPC。`transport::proto_json` 复用固定 `prost-reflect` 的规范 JSON 映射，`uint64` 输出十进制字符串，`bytes` 输出 Base64，枚举输出 Schema 名称，空文本与空字节仍保留 `oneof` 成员。描述符由 Buf 生成并提交，进程只创建一个描述符池；普通内部调用继续使用 `McpFileReadRequest`、`McpFileChunk` 等业务类型。

工具输入输出 Schema 由固定 `protoc-gen-jsonschema` 从同一份 Proto 生成。每个产物包含本地 `$defs`，MCP 适配只展开根引用，不维护重复字段。生成脚本同时比对 Rust、TypeScript、描述符和 JSON Schema。

结束会话的状态保存在现有注册表内，最多 128 条，保留时间为闲置 TTL 与五分钟中的较小值。记录仅保存标识、案件、原因与时间；原有 reader 随会话释放。记录保留期间区分 `EVIDENCE_SESSION_CLOSED` 和 `EVIDENCE_SESSION_EXPIRED`，记录到期或未知标识返回 `EVIDENCE_SESSION_INVALID`；跨案件访问统一返回 Invalid。

新建会话在读取、编码、取消检查和审计全部成功后发布给客户端。请求失败时由 `Invocation` 的待发布资源释放路径关闭新建句柄。已有句柄的失败请求不自动关闭其他调用仍在使用的会话。

### 7.4 预览会话

预览会话持有实际读取范围，打开响应返回文件会话绑定。

- `domain::evidence_io::OpenedFile` 保存 `FileHandleInfo` 与 `SourceBinding`。
- `EvidenceService::open` 接收可选预期绑定。新建会话验证失败时释放该会话并返回错误。
- 会话持有原有 `SourceReadScope`，建立时派生完整绑定。
- `EvidenceService::read` 返回 `BoundFileRange`，使用同一次注册表访问取得原范围与来源修订。
- 原始字节采用 `FileRange.raw_bytes`，消息转换时直接转移到 Protobuf `data`。

阶段六将打开入口改为必需的目录文件引用与可选的文件会话绑定：

文本、文档、图片、图片元数据、统计检查、媒体、NTFS 和注册表预览均复用已打开会话。请求只携带 `handle_id` 与该用例的必要参数；服务通过会话保存的读取范围和文件引用定位输入。每个响应返回同一份实际文件绑定。图片使用 Protobuf `bytes`，媒体统一使用 `evidence-media://handle/<URL-safe Base64>`，原始文件读取不再创建 Base64 数据地址。

- `file_ref` 使用现有领域类型 `EvidenceRef::file(GenerationRef, FileEntryId)`，表示目录记录所属的案件、来源修订、目录代次身份与本地记录 ID。
- `expected_session_binding` 只接受此前 Viewer 为同一个文件返回的 `EvidenceBinding`，用于显式验证同一字节版本。来源目录范围的 binding 不传入该字段。
- 先验证 `file_ref` 的来源修订与目录代次，再准备实际文件范围；逻辑文件与归档的实际文件身份加入范围后，精确比较 `expected_session_binding`。
- 两项验证分别执行：目录版本比较不使用 `scope_fingerprint`；文件会话绑定继续比较完整 fingerprint、采集身份、来源修订、代次与依赖。
- 删除仅凭 `file_id` 打开文件的入口。预期目录或文件范围已经变化时返回 `EVIDENCE_BINDING_CHANGED`，不接受另一类 fingerprint，也不重新选择当前来源。
- 前端显式刷新先取得新的目录文件引用，再建立新会话并清空旧字节缓存与范围。handle 过期和绑定变化均不触发自动重开。

内部来源读取使用 `SourceReadSession::open_bound(root, scope)` 或 `SourceReadContext::new_bound(source_connection, case_connection, root, scope)`。案件、来源和采集身份由同一范围派生，连接归属在创建边界验证；缓存状态不保存可替换的身份。worker 接收调用方准备的范围，读取过程中不重新选择当前来源。

`FileSystemReader::read_capabilities()` 明确范围读取与 seek 的成本。普通随机预览使用原生游标或有界范围适配；NTFS/FAT/exFAT 的全文缓冲 seek 不进入该路径。普通 tar 使用直接定位，gzip 明确表示前缀解码与重放。通用文件系统构造接收已解析类型、位置和长度，并使用分区窗口约束实际读取；窗口继续转发来源范围、读取控制、资源与原生追踪。

来源格式构造归于 `evidence-access::source_runtime::factory`，E01 复用原案件缓存和打开计划，Android sparse 的映射分配受元数据上限及 reader 预算约束。LVM 请求缓存归于 `evidence-access::lvm`，成员类型和已准入读取器由调用方传入，VG/LV/PV 身份继续校验。

### 7.5 文件浏览与搜索

文件浏览与搜索命中使用同一种目录证据引用，复用 `domain::evidence_lineage::{EvidenceRef, GenerationRef}`：

```rust
let generation = GenerationRef::new(
    source_revision,
    catalog_scope.generation_identity(),
)?;
let evidence_ref = EvidenceRef::file(generation, FileEntryId(local_file_id))?;
```

`GenerationRef.generation` 保存已经验证的目录不可变身份，沿用现有 `SourceReadScope::generation_identity()` 语义。该字段作为不透明字符串传递；索引代次、Fjall 目录名称和文件读取范围 fingerprint 各自保持原有含义。

阶段六新增 `proto/meow/evidence/v1/reference.proto`，文件引用的生成字段如下：

```protobuf
syntax = "proto3";
package meow.evidence.v1;
import "meow/common/v1/identity.proto";

message GenerationRef {
  meow.common.v1.SourceRevisionRef source_revision = 1;
  string generation = 2;
}

message FileEvidenceRef {
  GenerationRef generation = 1;
  string file_entry_id = 2;
}

message EvidenceRef {
  oneof target {
    FileEvidenceRef file = 1;
  }
}
```

Viewer 打开请求在阶段六调整为以下结构；第 4.3 节描述阶段四的 Schema：

```protobuf
message OpenFileHandleRequest {
  reserved 1;
  reserved "file_id";
  optional meow.evidence.v1.EvidenceBinding expected_session_binding = 2;
  meow.evidence.v1.EvidenceRef file_ref = 3;
}
```

Rust 转换入口必须验证 `file_ref`、`target.file`、`generation` 和 `source_revision` 均存在，再调用现有领域构造器；缺失字段、空本地 ID、无效修订及其他引用种类直接返回校验错误。TypeScript 使用生成的 `fileRef`、`expectedSessionBinding`、`target.case === 'file'`、`target.value.generation`、`fileEntryId`、`sourceRevision` 字段；消息字段在生成类型中的可选性不改变业务必需条件。`sourceRevision.revision` 保持 `bigint`。

**文件浏览与打开**

- 文件目录行与搜索命中增加必需的 `evidence_ref`，TypeScript 字段为 `evidenceRef`。现有文件 ID 可作为界面记录键，由后端从同一引用派生，不再作为打开文件的独立权威输入。
- 每个来源或目录页只验证一次目录范围。`FileNamespaceSnapshot` 提供 `generation_ref()`，从已持有的范围与 manifest 派生引用；既有浏览入口复用相同目录版本检查。
- `EvidenceService::open` 接收 `&EvidenceRef` 与 `Option<&SourceBinding>`。只处理 `EvidenceKind::File`，校验当前案件，再按引用携带的来源修订建立范围，比较目录代次身份。
- 文件路由由验证后的来源 ID 与本地记录 ID 派生 `GlobalFileId`，复用原有安全路径、准备 reader 与会话注册流程。目录版本在准备前后均需成立，之后才返回 handle。
- 当前打开策略要求引用仍对应可读取的已发布目录；过期引用要求刷新目录或搜索，不新增历史目录解析器，不根据旧 ID 查询并转读最新来源。
- 前端搜索预览的 `toFileEntryRow` 保留 `evidenceRef`，文件预览与提取入口继续传递完整引用。查询键包含案件、来源、本地 ID、修订的十进制字符串和目录身份，避免直接对含 `bigint` 的引用执行 JSON 查询键哈希。

**搜索输入与发布**

- `SearchProjectionMarker` 增加 `catalog_generation: GenerationRef`，现有 `generation` 继续表示索引代次，`input_revision` 继续表示投影输入修订，信封版本从 1 升至 2。
- 索引构建开始时从同一次已解析并验证的目录输入取得 `catalog_generation`，与 `MetadataProjection` 一同传到发布阶段；提交时验证原输入，不重新查询当前修订来补写引用。
- 读取侧只接受当前信封版本；删除旧信封读取、自动迁移和目录修订推断。
- 发布读取入口返回已验证的目录输入。查询侧同时核对目录修订与代次、投影输入修订、索引代次和 schema，实际打开的 `CachedSession` 必须与发布记录一致。
- `SearchSource` 保存该 `GenerationRef` 与验证范围。`file_hit` 从这份引用和命中的本地 ID 构造 `EvidenceRef::file`，不为每条命中重新查询数据库或读取证据字节。
- 游标保存按来源稳定排序的完整输入身份集合的规范 SHA-256；每项包含案件、来源、来源修订、目录代次、索引代次、schema 与 opstamp。续页逐来源解析实际输入并重新计算摘要，任一身份或来源集合变化均拒绝续页。每个来源的位置仅保存结果总数与 `after` 排序键，案件与查询身份各保存一次，沿用通用游标编码和大小上限。
- `crates/app-services/src/search_service/case_search/source.rs` 的计数比较保留为辅助信号，完整覆盖由全部输入版本与发布身份共同判定。

### 7.6 图谱

- 网络事实在采集时保存由同一目录范围派生的 `EvidenceRef`；持久化与图谱投影直接传递该引用。
- `InfrastructureEvidence` 使用生成的 `evidence_ref`，包含案件、来源、修订、目录代次与本地文件记录标识。
- 前端 `frontend/src/features/infrastructure/model/use-cluster-workspace-model.ts` 比较完整文件引用，复用 `sameFileReference` 与 `fileReferenceIdentity`。
- 跳转标识由 `EvidenceRef` 生成，不再用字符串拼接补齐来源前缀。

### 7.7 挂载与仿真

逻辑挂载是唯一完全没有范围校验的读取路径，`crates/source-reconstruction/src/mount_service/open.rs:41` 按路径打开镜像后直接解析文件系统。

- `prepare_mount_session` 增加可选预期绑定。
- `open_partition_filesystem` 改为接收 `SourceReadScope`，打开 reader 后调用 `scope.wrap(reader)`，入口在 `crates/source-kernel/src/source_runtime/read_scope.rs:236`。
- 改动集中在 `crates/source-reconstruction/src/mount_service/filesystem_factory.rs:14`。

物理挂载的 `source_binding` 目前只写日志，`apps/desktop/src-tauri/src/physical_mount_registry.rs:84`。

- `PreparedPhysicalMountSource` 改为携带 `SourceBinding`。
- `PhysicalMountEntry` 增加绑定，`status` 与 `list` 返回前比对。

`MountService` 持有逻辑挂载会话与后端，`PhysicalMountRegistry` 只负责桌面资源注册，不再独自决定证据绑定。`EmulationService` 持有准备计划、读取范围、介质集合和会话生命周期，`EmulationEntry.source_scope` 从桌面可写字段改为会话内部资源。

单盘仿真的父盘标识只由案件、来源、镜像类型计算，`crates/source-reconstruction/src/mount_service/emulation.rs:37`。

- 改为由 `SourceBinding` 派生身份摘要。

组合仿真的预检计划与打开介质分离，`apps/desktop/src-tauri/src/emulation_registry/media.rs:69` 重新解析成员。

- 增加 `require_plan_matches`，比对排序后的 `(dataSourceId, sourceRevision, logicalBytes)` 三元组集合。
- `apps/desktop/src-tauri/src/emulation_registry/media_materials.rs:50` 的依赖记录从标识改为完整修订。

### 7.8 派生来源

`crates/app-services/src/nested_evidence_service/register.rs:135` 的 `bind_nested_parent` 重新查询父来源当前修订。

- 签名改为接收 `&SourceRevisionRef`。
- 调用点已持有父修订，`apps/desktop/src-tauri/src/evidence_task_jobs/worker.rs:204`。
- 内部保留 `require_current` 复核，删除 `current()` 查询。

### 7.9 分析与报告

**分析输入**

`NativeProcessingRequest` 接收 Runtime 已解析的采集引用与读取范围，普通 Rust 调用直接传递领域类型：

```rust
pub struct NativeProcessingRequest<'a> {
    pub case_conn: &'a rusqlite::Connection,
    pub case_root: &'a Path,
    pub capture: SourceCaptureRef,
    pub scope: SourceReadScope,
    pub cancel: Arc<AtomicBool>,
    pub run_budget: source_kernel::resource_budget::ResourcePool,
    pub kind: NativeProcessingKind,
    pub analysis_mode: ImportAnalysisMode,
    pub projection_policy: TimelineProjectionPolicy,
    pub max_workers: Option<usize>,
    pub read_runtime: analysis_core::analysis_service::AnalysisSourceReadRuntime,
    pub run_id: &'a str,
    pub progress: Option<&'a dyn NativeProcessingProgress>,
}
```

- `structure_runtime/native_processing/execute.rs` 将同一个 `SourceReadScope` 的 clone 交给 `snapshot_session` 和处理器，复用原有连接、范围缓存与租约。
- 删除请求中独立的 `case_id`、`source_id`；`ProcessingInput` 从 `capture.source` 派生所需的 `CaseId` 与 `DataSourceId`，后续处理使用这份已验证输入。
- `admission::open` 保留案件数据库路径、来源归属、平台、取消和资源参数检查，删除 `current()` 与重新建立范围的操作。
- 执行前比较 `binding_for_scope(&request.scope).capture()` 与 `request.capture`，同时比较来源修订和采集标识；范围与采集引用不一致时禁止产生副作用。
- 通过既有 `SourcePublicationLease::acquire_verified_scope` 完成范围验证并建立发布租约；不在同一入口重复执行具有相同验证内容的 `validate_full()`。
- 执行后的来源修订比较、目录清单比较、实际输出代次检查、取消检查与 publication fence 继续保留。

**已绑定分析能力**

`analysis-core::analysis_service::AnalysisInput` 借用本次处理的案件与来源连接，保存既有读取范围、发布许可和平台。字段私有，构造时检查连接的规范路径、来源归属、平台与读取许可。`run_bound_analysis` 接收该输入和 `AnalysisRequest`，后者包含确认基线、类别、运行标识、取消信号和运行资源。候选发现、资源准入与代次创建均使用这份已验证输入。

`AnalysisSourceReadRuntime` 共享当前 BitLocker 解锁 registry 和实际 `PluginLoadReport`，并保存 worker 设置。应用能力入口、Runtime 操作和原生处理直接传递该对象；分析循环复用已加载的 DLL 句柄与读取资源。

`ArtifactContext<'input>` 的 `reader` 为 `Box<dyn Read + 'input>`。同步解析器借用已读取字节，Windows 原生分析使用 `Cursor<&[u8]>`。插件 C ABI 保留其缓冲、编码及释放规则。

**插件专项运行**

```protobuf
message PluginRunRequest {
  meow.common.v1.SourceCaptureRef capture = 1;
  string client_request_key = 2;
}
```

- `run_plugin_extraction` 解码请求后调用 `app_services::analysis::AnalysisService::start`，响应复用 `meow.structure.v1.RunReferenceResponse`。
- 提交事务登记请求、Job 与 Run；案件和来源身份从 capture 派生。重复请求使用相同输入摘要时返回原运行，输入不同返回冲突。新请求在同一登记事务中验证原 capture，来源换版返回输入错误。
- 执行选择为 `NativeProcessingSelection::Plugins`，profile 为 `native-plugins`，类别限定为 `PluginArtifacts`。运行复用来源队列、Interactive 优先级、预算、取消与共享状态事件。
- 活动参数保存实际插件策略身份。执行使用同一份已加载插件报告，结果中的 `pluginPolicy` 从实际执行集合生成；原生处理与 Runtime 在封存前检查该身份。
- 前端提交后使用共享运行状态、取消和重试接口，按运行及 attempt 接收进度，终态刷新相关查询。

**确认基线与类别覆盖**

- `AnalysisBaseline::resolve` 从来源 Artifacts 能力的确认回执读取 `AnalysisResultRef`，检查来源修订、采集标识、目录身份和结果代次。对象保存完整 `SourceBinding`、规范案件目录与只读 generation handle。
- `run_bound_analysis` 在资源准入和候选发现之前比较 baseline 与 AnalysisInput 的绑定及案件目录；旧修订和同号不同工作目录组合立即失败。
- 基线准备使用前次确认结果的集合验证器，按 512 条和 4 MiB 的分页分别校验 Artifact 与 Timeline 数量及摘要；使用当前预算预留 12 MiB，并在逐页、逐条处理时检查取消。校验保留同一个 `SourceReadSnapshot`，后续克隆直接使用该快照。
- 增量输出克隆已确认基线，并记录其 `AnalysisResultRef`。谱系依赖指向该已确认结果对应的语义 Assertion，执行记录保存完整结果引用。没有确认结果时使用原目录代次，清除 Artifact、Timeline、相关索引与计数；保留独立的 Parser 记录。当前可见的未确认分析结果不进入继承集合。
- `NativeProcessingManifest` 保存 `selected_categories`、`covered_categories`、`baseline` 和 `plugin_policy`。本次选择的类别先从继承覆盖中移除；本次执行完整成功时重新加入。Artifacts 能力按全部必要类别的实际覆盖发布 ready 或 partial。
- 没有候选且没有平台目录输出时，已确认且仍为当前的基线复用原 generation；实际运行、attempt、回执和策略信息继续生成。插件已加载但没有匹配文件时采用相同规则，并保留插件加载审计。
- 复用当前代次时比较已验证快照的可见序列；准备后数据发生变化立即返回输入错误。该比较不重新扫描集合。新增回执和谱系保存仍产生其自身必要写入，数据 generation 不复制、不写入。

**来源元数据与发布顺序**

- `MetadataPublication` 在同一个 Fjall 更新许可内记录当前代次的可见序列和读取快照，保存原 `SourceStore`。`StagedGeneration` 同时持有该输入、父代次名称与新代次目录。
- 增量分析从已确认快照继承分析记录；当前目录元数据必须逐项一致；独立发布元数据按当前固定快照同步新增、更新和删除。候选失败时，只从本次保存的已确认原始快照恢复该候选所属记录。
- 分析、时间线及雕刻发布统一取得 SQLite `Immediate` 写事务，再调用 `StagedGeneration::bind`。该调用比较原父代次和可见序列，返回 `GenerationPublicationGuard`；调用者持有保护对象直到控制事务提交完成。冲突直接返回类型错误。
- `NativeProcessingSelection::All` 使用现有能力角色规定同一来源的处理顺序：Artifacts、Android 或 Unknown Platform 产生 `native-processing-timeline-input`；Timeline 完成后产生 `native-processing-search-input`；Search 消费该输入。独立 Search 继续消费已发布目录。不同来源维持原有并行调度。
- 搜索在取得 SQLite 写事务之后选择当前代次并写入发布标记；时间线同时核对当前代次标记和控制数据库完成记录。全部来源修订、范围、清单及取消验证继续由原所有者执行。

**确认与结果保存**

- `completion_fence::commit_success` 继续在同一个案件事务中保存回执、检查点、活动成功状态、谱系登记和能力结果。`SourcePublicationFence` 覆盖该事务的提交窗口。
- `AnalysisResultRef` 继续保存 `source_id`、`receipt_id`、`output_sha256`、`manifest_sha256`、`generation_name`，其中 `generation_name` 为 `analysis-results/<receipt-id>`；实际页面库为 `analysis-results/<attempt-store-id>`。快照回执 v2 同时绑定尝试库定位摘要和整个回执的内容摘要；从回执直接定位，不依赖当前 attempt，也不扫描或回退到其他库。
- 对于已成功执行、尚未发布且结果缺失或损坏的导入，有两个独立操作：重试发布使用原 attempt；重新生成绑定当前发布出错的 attempt，保留原 Run、Job、请求和历史回执，在新的 attempt 库内重新执行。旧库不被重置或覆盖。被重新生成替代的尝试仍保留溯源和投影记录，但不再参加自动投影补跑，也不再作为新提取的分析基线，以免新执行再次读取损坏的历史库。其他已验证的分析基线按原规则处理。
- 制品代次来自已验证结果正文的 `NativeProcessingResult.manifest.generation`。目录不可变身份、结果存储引用与制品代次名称分别维持各自含义。
- `SourceCapabilityRow` 增加 `result_generation_name: Option<String>`。原生处理发布结果时，从同一份 `NativeProcessingResult` 写入制品代次，并与 `result_source_revision`、`result_attempt_id`、`result_owner_id`、`result_receipt_id`、`result_sha256` 一同提交。
- 既有能力记录、成功活动与结果回执继续承担发布判定，结果正文提前写入后仍须通过成功事务才能成为正式报告输入。

**报告选择**

- 报告请求的 `analysis_receipts` 使用生成的 `ReceiptRef` 消息，TypeScript 字段为 `analysisReceipts`，能力入口转换为 `Vec<domain::evidence_lineage::ReceiptRef>`。引用包含 `kind`、`generation`、`id`，来源修订通过 `generation.source_revision` 传递；修订保持 `uint64` 的完整精度。
- 显式列表非空时，必须覆盖本次选中的全部来源，同一个来源只允许一份 `SnapshotAnalysis` 回执；跨案件、重复来源、缺失选中来源或种类不符直接返回错误。
- 请求未指定回执时，从选中来源的能力已发布结果解析并固定每个来源的 `ReceiptRef`，不按当前 Fjall 指针推断已确认分析。
- 使用现有 `StructureReceiptRepo` 与活动仓储核对成功活动、来源修订、attempt、owner 和输出回执的关联；复用 `EvidenceLineageRepo::native_receipt` 验证已登记的精确回执引用。单独存在的结果信封或回执正文不能替代成功活动关联。
- 调用 `persistence_source::analysis_results::read_analysis_result`，核对返回回执、结果摘要与所选引用。正文按 `NativeProcessingResult` 解析，核对其来源修订、处理类型与制品集合；缺省选择还需核对能力记录的全部 `result_*` 字段。
- 按 `NativeProcessingResult.manifest.generation` 打开制品，比较所选目录身份与该代次的目录清单，并使用同一个有界快照完成报告扫描。
- 正式报告扫描的实际记录必须通过原 collection 验证器，再应用报告章节过滤。缺失结果、未确认结果、来源变化、代次缺失或集合摘要不符均返回错误。
- Artifacts、Email 与 Plugins 的确认结果均可作为报告输入；插件增量保留的原生分析记录由同一份结果清单、代次和集合摘要证明。
- `ReportLineage` 的固定输入使用已确认分析对应的语义 Assertion，继续记录实际选中制品和父文件；每个来源只查询一次该 Assertion。报告记录保存完整分析回执引用、来源修订、结果摘要、制品代次和报告逐条摘要。
- 报告封存继续复用现有事务、来源范围和 publication fence，复核所选成功回执及来源输入。后续新分析不改变已经选择的回执；所选输入失效时终止导出。

**按代次读取与回收**

在 `persistence_source::runtime` 增加来源所属的按代次入口，复用 `ReadOnlyStorageRuntime::open`：

```rust
pub fn open_source_generation_read_only(
    case_root: impl AsRef<Path>,
    source_id: &str,
    generation_name: &str,
) -> Result<ReadOnlySourceStorageHandle, StorageRuntimeError>;
```

- 使用已登记来源路径、现有代次名称校验及规范路径验证，目标目录必须属于同一案件和来源。保留现有来源连接与 storage handle 的生命周期，读取期间由原有资源所有权阻止回收。
- 既有 `publication/analysis_gc.rs` 的 reserved 集合纳入能力已发布结果的 `result_generation_name`，同时保留当前代次、目录依赖及既有回收意图规则。新结果确认后，通过原有 GC 流程回收不再被保留的代次。
- 共享数据库登记保存最后所有者的关闭完成信号。`DatabaseState` 的 keyspace、engine 和 catalog 完成析构后，由最后一个关闭保护对象发送通知；同路径重新打开等待该通知。最后一个强引用释放与 engine 完成关闭分别处理。
- 回收在来源独占许可内完成保留条件核对、关闭和隔离改名，随后释放来源许可并删除隔离目录。隔离目录的关闭保护保持至删除结束；每个持久化回收意图从读取或创建到完成均持有自身独占许可。目录检查和删除的 I/O 错误直接传递给调用者。
- 已回收的历史代次返回不可用错误，不重新选择当前代次。

**集合验证与性能**

- 复用 `evidence_lineage_repo/snapshot_evidence/analysis.rs` 的 collection 验证器，公开报告需要的必要接口，沿用现有来源检查、记录序列化、长度前缀、累计数量与摘要算法。
- 报告在已有的有界制品分页中累计完整制品集合摘要，并生成选中章节的摘要和谱系，一次扫描完成。
- 制品报告只验证所需的制品 collection，不要求扫描无关的 timeline，也不重复扫描制品来重新计算同一摘要。

**原生谱系发布与恢复**

- `publish_projection_execution_in_transaction` 在同一 SQLite 事务内完成断言、必要关系与执行关联发布。`ProjectionExecutionAuthority` 绑定原事务、owner、work 与完整回执。
- `AssertionDefinition::normalized` 规范 `payload` 对象字段顺序；全部类型字段继续使用原类型编码。重复发布按案件与版本主键读取完整正文、关系和账本序列，比较完整内容后复用序列；正常版本读取继续执行类型反序列化与语义身份验证。
- 事务内验证采用有界后序遍历，最多保留4096项完成记录、4096项当前路径和16384项待处理引用。记录淘汰后重新验证，公共可用性查询保留自身4096项上限。任意来源、范围、策略或回执不符均拒绝发布。
- 原事务发生其他写入时，`total_changes()` 使已完成验证记录失效并复核回执。新增文件、制品或其他输出的必要关系后，同步清除相应事务验证缓存。
- 恢复逐页核验持久化活动、检查点和原回执。逐页恢复中间窗口时，已全部完成的窗口直接执行能力发现与资源释放；出现未完成工作时启动执行器。恢复结束后由统一运行入口执行最后的调度。显式目标完成后释放已退出窗口的能力、证明及绑定失败记录，继续保留种子、等待锚点和活动输入。
- 恢复发现输入不可用时，历史活动和回执保持原记录，当前目标和目标结果移除对应无效证据。独立有效回执继续保留，结果按有效证据确定完整、部分或失败状态。

### 7.10 能力矩阵

能力行已记录结果来源修订、尝试、所有者、回执与摘要，`crates/persistence-sqlite/src/repositories/source_capability_repo.rs:21` 至 `:25`，写入在 `crates/import-core/src/import_pipeline/capability.rs:56` 至 `:67`。

`SourceCapabilityDto` 返回可选的 `resultReceipt` 与 `resultSha256`。`resultReceipt` 复用领域 `ReceiptRef`，同时携带回执种类、来源修订、目录代次身份与回执 ID；前端从该引用取得来源修订和回执标识，不再维护独立的同义字段。结果引用由成功活动回执与能力结果字段共同验证，查询不读取原始证据字节。

#### 案件级投影发布

案件图谱、关联与基础设施网络事实由同一个案件任务重建，不由查询入口触发写入。来源级搜索、制品和时间线仍按各自回执读取，不受案件投影任务阻塞。

1. 开始重建时捕获就绪来源的修订、原生存储代次、目录/制品/时间线记录修订以及基础设施的宿主来源映射，并在案件库关闭投影发布门。独立存储中的图谱与关联缓存可以提前准备，但不能作为已发布结果返回。
2. 最终事务重新核对输入，把基础设施网络事实、来源请求确认、运行后续确认和代次发布标记一起提交。失败或取消不发布本次代次。案件重开时从同一个任务恢复待发布、输入变更或尚未确认的投影请求。
3. 只读查询在返回案件投影前复核代次。图谱沿用缺失/过期状态；关联与基础设施在待发布期间明确拒绝提供结果，不把部分结果当完整结果。没有注册投影任务的案件仍可查询现场计算的关联与基础设施数据。

能力面板区分上一次有效结果和当前运行尝试。读取时核对回执绑定的代次、来源输入和对应的集合修订；其他能力切换来源的当前代次不等于废弃已有结果。失效回执留作历史记录，不用于当前分析。不新增独立的案件投影重算入口。

### 7.11 案件与来源查询

`meow.cases.v1` 定义案件生命周期消息，`meow.sources.v1` 定义来源摘要、案件指标和最近对象。案件元数据直接使用 `domain::CaseMeta`；来源摘要使用 `domain::source_query`。最近案件的持久化模型由桌面端 `recent_store.rs` 拥有。

来源响应从同一 `SourceReadScope` 派生 `capture` 与 `catalog_generation`。`ready_metadata` 通过既有 reconstruction 只读入口读取来源信息，普通目录浏览继续使用目录就绪入口。BitLocker 消费 `capture.source`，不在来源摘要重复保存另一份来源修订。

新增与修改位置：

- `proto/meow/{cases,sources,imports}/v1/`。
- `crates/domain/src/source_query.rs`。
- `crates/transport/src/{cases,sources,imports}.rs`。
- `apps/desktop/src-tauri/src/commands/case_commands/{close,transition,metrics/sources,recent_store}.rs`。
- `apps/desktop/src-tauri/src/commands/import/{pipeline,schedule/request}.rs`。
- `frontend/src/lib/api/{case,source-codec,files}.ts`。

### 7.12 BitLocker 与 Hex 搜索

BitLocker 请求使用 `SourceRevisionRef` 与分区编号。`BitLockerSource` 持有来源、分区、读取范围和 reader factory；字典任务复用该对象。卷状态和字典状态返回该范围的 `SourceBinding`。凭据解码后直接转交 `Passphrase`，不在边界重复复制凭据。

字典任务注册表原子取得卷的执行资格，每次尝试使用独立任务身份。进度和取消核对任务身份；终态保持原值。注册尚未完成时保留取消请求，任务注册成功后处理。预览缓存刷新沿用 `refresh_source`；来源撤销由来源生命周期入口执行。

Hex 搜索使用完整文件 `EvidenceRef`，任务复用条件包含引用、模式、实际模式字节与结果上限。前端请求序号隔离同一文件连续搜索的响应。扫描进度借用匹配列表，发送条件满足后才复制；最终结果转交列表所有权。

新增与修改位置：

- `proto/meow/bitlocker/v1/bitlocker.proto`、`preview/hex/v1/hex.proto`。
- `crates/domain/src/{bitlocker,hex_search}.rs`。
- `crates/app-services/src/bitlocker_service/{source,operation,dictionary}.rs`。
- `apps/desktop/src-tauri/src/state/{bitlocker_dictionary,hex_search}.rs`。
- `frontend/src/features/files/{bitlocker,hooks/use-bitlocker-volume,hooks/use-hex-search}.ts`。

### 7.13 Investigation steps and audit chain

Notebook and Ledger commands, DTOs, and paging state are not registered in production. Reports and evidence snapshots still use the case audit hash chain. Search provenance and import-phase attempt counting still write to and read from the case-bound investigation steps. Migration `0102_retire_notebook_query_state.sql` removes only derived cursor revisions and their triggers; existing note, citation, and sealed-batch records are not erased. Fresh case databases omit the retired `notebook_entries`, `evidence_citations`, and `forensic_ledger_batches` tables. Creating or reopening a case requires its audit event and corresponding ledger entry to be written together; a case with missing audit tables is rejected before recovery starts.

### 7.14 制品与时间线查询身份

`ArtifactRow` 与 `TimelineRow` 携带自身 `EvidenceRef`、来源对象 `source_ref` 与 `ResultOrigin`。`ResultOrigin` 记录实际存储代次、集合记录修订和确认状态。单条读取要求传入原引用；分页游标通过固定长度的来源身份摘要拒绝来源修订或代次替换。

`result_record_revision` 在原成功发布事务内和能力回执、结果代次一起保存。查询核对已确认回执、实际代次与记录修订，不重复读取分析结果正文。复制产生的其他存储代次需要自身的确认依据。

同一查询建立一次来源依赖与撤销租约。页面前后检查实际代次、集合修订与租约；数据库版本变化时重新验证依赖与发布状态。查询结束释放原 native handle，未增加全局查询缓存。

## 8. 校验性能设计

### 8.1 成本分解

`SourceReadScope::validate()` 的执行路径，`crates/source-kernel/src/source_runtime/read_scope.rs:175` 至 `:213`：

1. `validate_epoch()`，其中包含物理文件身份检查。
2. 读取案件库 `data_version`。
3. 版本变化时重采依赖绑定、对象版本与发布记录并序列化比对，`crates/source-kernel/src/source_runtime/read_scope/snapshot.rs:58` 起。
4. 读取控制库代次绑定名称。
5. 读取代次清单与封印文件并计算摘要，`crates/persistence-fjall/src/source_generation.rs:310` 至 `:332`。

读取路径在每次 `read` 前后各调用一次，`crates/source-kernel/src/source_runtime/read_scope/reader.rs:25`、`:29`，`crates/evidence-access/src/file_service/source_read/scope.rs:87`、`:89`。E01 按解压块推进，校验次数与块数同阶。

第 5 步成本最高：两次文件读取加一次摘要计算。第 3 步随依赖数与对象版本数增长。

### 8.2 缓存设计

复用范围已经拥有的数据库连接与状态。案件连接继续使用 `Database.data_version`，来源控制连接把版本与已验证绑定保存在同一个互斥状态内：

```rust
struct Generation {
    native: ReadOnlySourceStorageHandle,
    binding: String,
    root: std::path::PathBuf,
    control: Mutex<GenerationControl>,
}

struct GenerationControl {
    connection: rusqlite::Connection,
    data_version: Option<u64>,
    verified_binding: String,
    current: ReadOnlySourceStorageHandle,
}
```

`validate_cached()` 流程：

1. `validate_lease()`。
2. 验证当前范围拥有的物理文件身份。
3. 读取案件库 `data_version`；变化则重新采集快照并比对。
4. 读取控制库 `data_version`；变化则重新查询当前代次绑定。名称变化时比较目录不可变身份；相同内容的新代次保持现有允许读取的语义。
5. 使用现有清单与封印验证函数核对已打开代次；当前绑定指向其他代次时也核对该代次。
6. 再次执行租约与物理验证，失败时清零结果缓冲区。

只有验证成功才更新对应连接的缓存版本。工作连接分别保存自己的版本，继续共享物理范围与撤销资源。

数据库版本不能观察独立修改的 Manifest 与 seal。逻辑范围边界继续验证这些文件，缓存仅减少重复的数据库快照采集与绑定查询。范围内部的连续读取复用该次验证，不增加文件监控、定时器或通用缓存框架。

### 8.3 采集去重

`capture_with_policy` 对每个依赖分别查询存储、修订与来源类型，`crates/source-kernel/src/source_runtime/read_scope/snapshot.rs:58` 起。改为先按来源收集一次元数据，再构造绑定条目。

### 8.4 读取循环

已有范围前后验证的内部 reader 使用 `validate_lease()`。直接交付给提取器、分析器或其他调用方的流式 reader 保留范围前后验证。通过明确的内部构造入口区分这些用途，不增加运行时自动判断或兼容路径。

预览、媒体、文件提取、挂载窗口、结构页面、reader 本地缓冲区与共享 leaf cache 的命中路径均执行范围验证。仅在填充缓存时验证不足以保护之后的读取。

RAW/E01 目录范围通过 `content::acquire_catalog_scope()` 复用登记快照中的物理路径，并在绑定句柄后复核登记身份。已经拥有来源范围的 reader 不再重复包装；BitLocker 等拥有者继续负责自身解密验证。

`SourceReadScope::wrap_for_bounded_read()` 创建内部读取器，默认 `wrap()` 创建可直接交付的流式读取器。`SourceReadContext` 仅在有结束验证的头部读取、准备好的预览、提取外层 reader 保护范围内启用内部模式。

普通预览通过 `PreparedSourceFile` 持有已有 `SourceReadSession`，保留案件连接、来源连接、目录缓存和同一个范围。续读接口只接收注册表、案件标识和范围请求；打开时保存 BitLocker runtime。文件扫描与媒体读取复用会话读取器。

失效时仍清零已读取缓冲区并返回错误，保持现有行为。

### 8.5 协议条款

- 具有外层范围保护的内部读取循环只执行租约与失效标志检查。
- 直接交付的流式 reader 与缓存结果返回保留物理身份和代次文件验证。
- 数据库查询结果分别按各自连接的版本缓存。
- 会话期内只建立一次范围。
- 分页与批量共用一个绑定。
- 多来源结果按来源传输一次绑定。

## 9. 压缩

压缩与二进制传输分开验证，初始默认 `Identity`。

候选算法：

- LZ4：低延迟，解压快，工作区已有 `lz4_flex`。
- Zstd：压缩率更好，工作区已有 `zstd`。

本轮只接入一个实验开关，不同时接入两套实现。启用条件：

1. 目标数据类别有稳定压缩收益。
2. 端到端 p95 延迟改善，或带宽明显下降。
3. CPU 时间与峰值内存不超过预算。
4. 分块随机读取、取消与错误处理全部通过测试。

压缩发生在传输适配层，不改变证据读取层语义。`offset` 始终表示原始数据偏移，摘要针对解压后的原始字节计算。

默认不压缩的对象：JPEG、PNG、WebP、MP4、ZIP、7z、GZIP、已压缩 E01 容器、加密数据。RAW 镜像不预先归类，按真实样本测试结果决定。

## 10. 开发准则

以下准则在每一阶段都必须遵守。

**结构**

- 一个源码文件只负责一个用例或功能，不把多个职责合并。
- 能力入口按业务操作组织，内部 Planner、Pipeline、Scheduler、Repository、Cache 等实现保持私有。
- 不用 `pub use other_crate::*` 维持模块可见性，不新增只有转发作用的 Facade。
- 无状态逻辑保持函数；Trait 仅用于确实需要替换实现、隔离外部资源或第三方扩展的位置。
- `ImportContext` 等上下文只装当前能力所需依赖，不聚合全局状态。
- 测试与源码物理隔离，新增测试放 `tests/`。
- 生产文件不超过 500 行，函数不超过 100 行，`mod.rs` 与 `lib.rs` 不超过 200 行。
- 命令模块负责消息转换与能力调用；仓库返回值的边界转换可以直接使用该值的类型，SQL 访问保持在服务与仓库内，由 `scripts/check-command-sql-boundary.ps1` 检查。
- 生成的 Protobuf 代码视为普通生产源码，接受同一套体积检查。

**依赖方向**

- `domain` 不依赖 Prost、Tauri 或前端。
- `transport` 持有生成的 Protobuf 类型，不新增平行协议 crate。
- `persistence-sqlite` 不依赖 `transport`，`scripts/check-stage6-persistence-boundary.ps1:168`。
- 进程内调用传递 Rust 类型，不做编解码。
- `transport::proto` 只允许 `transport` 内部转换和 IPC 适配引用；`app-services`、`import-core`、`source-kernel`、`evidence-access`、`source-reconstruction`、`structure-runtime` 的生产代码不引用生成类型。
- `SourceBinding` 作为业务身份可以跨 Crate 传递，`to_proto`、`from_proto` 只在 `transport` 中实现。
- `transport` 的现有依赖不会在本轮全部移除。仅禁止新增生成 Protobuf 类型的内部依赖；已有 `transport` 类型的收敛按能力迁移执行。

**错误处理**

- 新代码使用 `thiserror` 定义类型化错误，不返回 `Result<T, String>`。
- 对外错误使用 `ApiErrorDto`，分类沿用 `docs/error-taxonomy.md`。
- 出错位置直接返回错误，不做静默回退。
- 失效时不自动切换到最新来源。

**数据**

- 64 位整数在 TypeScript 侧使用 `bigint`。
- 原始字节使用 `Uint8Array`，视图操作优先用 `subarray()`。
- 不在会话中缓存整个大文件。
- 请求体、块长度、解码预算全部有上限。

**Schema**

- `.proto` 是唯一来源，不手写同一消息的第二份定义。
- 生成代码不手工编辑。
- 字段编号与保留规则见 4.6 节。
- 生成器版本固定，不跟随最新版本漂移。
- 旧 JSON 传输在对应阶段直接删除，不保留兼容命令、双写 DTO 或前端 `number[]` 类型。

**测试**

- 只运行受影响模块的测试，不运行全量测试。
- 真实样本测试保持 `#[ignore]`，通过环境变量启用。
- 不使用 mock 伪造证据字节。

## 11. 开发流程

每个阶段按同一流程推进。

```mermaid
flowchart LR
  A[读取当前代码与守卫] --> B[修改 Schema 或类型]
  B --> C[生成代码]
  C --> D[实现服务层改动]
  D --> E[补充最小化测试]
  E --> F[运行受影响模块测试]
  F --> G[运行相关守卫脚本]
  G --> H[更新文档]
  H --> I[提交]
```

每阶段固定执行的检查：

```bash
cargo fmt --all -- --check
pnpm --dir frontend typecheck
pnpm --dir frontend lint
pnpm --dir frontend format:check
git diff --check
```

按阶段追加：

```bash
buf lint
cargo nextest run -p <受影响的 crate> -E '<受影响的测试表达式>'
pnpm --dir frontend test -- <受影响的测试文件>
powershell -ExecutionPolicy Bypass -File scripts/check-module-size.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-rust-function-size.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-command-sql-boundary.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-stage6-persistence-boundary.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-frontend-lockfile-policy.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-deny-exceptions.ps1
```

提交粒度：以完成并验证的一组业务调用链为单位提交，Schema、生成产物与全部使用方共同提交。每个阶段至少一个独立提交。

每阶段的提交必须只包含本阶段文件。工作区中的其他修改不得通过 `git add -A` 或 `git commit -a` 混入。

## 12. 阶段计划

阶段验收使用受影响模块的 Nextest，保持默认并发；类型检查与编译使用 Cargo check。每项失败核对实际执行语义与来源输入，确认原因后修改拥有该行为的实现或已经过时的测试。

当前验证记录：

| 范围 | 结果 |
|---|---|
| 阶段五 | 已验收，提交 `1172e0b0d` |
| 阶段四 | 已验收，提交 `4368eb388` |
| 阶段三 | 已验收，提交 `d6202b808`、`e9b28482d`、`eca1f252d` |
| 阶段二 | 已验收，提交 `f93abcf52` |
| 领域绑定与 Protobuf 转换 | 23 项 Nextest 通过 |
| 导入能力、证据能力、范围比对、嵌套来源 | 13 项 Nextest 通过 |
| 导入执行与资源租约 | 26 项通过；无文件系统来源的测试已按当前探测回执语义修订，定向复验通过 |
| 逻辑挂载、物理挂载、单盘与组合仿真 | 58 项 Nextest 通过 |
| 块读取、COW、生成 NTFS 介质与 LVM 介质视图 | 42 项 Nextest 通过 |
| 修订并发更新、缓存与预检复验 | 13 项 Nextest 通过，另有真实 ext4 预检缓存用例通过 |
| 分段读取失败后的缓冲区清零 | 4 项 Nextest 通过 |
| 应用服务测试目标 | `cargo check -p app-services --tests --keep-going` 通过 |
| Schema 生成一致性与 Buf lint | 通过 |
| 命令边界、能力边界及其自检 | 通过 |
| Rust 模块与函数体积 | 通过 |
| 桌面完整接线 | 79 项 Nextest 通过 |

阶段三验证记录：

| 范围 | 结果 |
|---|---|
| 预览、头部读取、源范围、注册表 | 136 项 Nextest 已全部通过，包含两项登记夹具修订后的定向复验 |
| 固定父修订、嵌套登记、提交验证与会话续读 | 12 项 Nextest 通过 |
| 桌面预览、媒体、挂载与仿真 | 76 项 Nextest 通过 |
| 数据库快照缓存、物理身份、清单与封印 | 36 项检查中的修订删除和后继代次两项已定向修复复验；其余测试通过 |
| 结构读取、资源释放与原生读取记录 | 36 项已通过，包含物理身份、MD 共同依赖与 4097 真实回执用例修订后的定向复验 |
| 校验查询成本 | 两项 SQLite authorizer 观察测试通过：缓存命中不读取业务表，外部提交只刷新对应连接 |
| 核心公开 API 与测试目标 | `cargo check -p source-kernel -p evidence-access --tests --keep-going` 通过 |
| 测试物理布局 | 通过，生产源码未增加测试布局债务 |

阶段四验证记录：

| 范围 | 结果 |
|---|---|
| Protobuf 绑定与 Viewer 消息 | 10 项 Nextest 通过 |
| 真实逻辑文件、归档与错误传递 | 11 项 Nextest 通过，包含 4 KiB、64 KiB、1 MiB、完整 uint64 和恢复 mtime 后的重开拒绝 |
| 读取范围、预览、媒体和桌面 Raw 适配 | 118 项 Nextest 通过，保持默认并发 |
| 前端编解码、位置解析、会话归属和缓存上限 | 58 项无 mock 函数测试通过 |
| 前端类型、格式、ESLint 与生产构建 | 通过 |
| 应用服务测试目标 | `cargo check -p app-services --tests --keep-going` 通过，私人样本仅检查编译 |
| Schema 生成与边界规则 | Buf lint、重新生成比对、命令、能力、媒体、查询、MCP、模块、函数和测试布局检查通过 |
| 独立审查 | 后端与修订后的前端通过；实际文件身份属于会话范围，缓存只保存八块已验证数据 |

本阶段验证了实际文件、生成编解码与 Tauri Raw 类型适配；真实 WebView 的交互和 IPC 延迟测量属于后续运行验证。

阶段五验证记录：

| 范围 | 结果 |
|---|---|
| 规范 JSON 映射 | 10 项 Nextest 通过；生成 Schema 的 30 组正反例通过 |
| 真实文件会话、绑定失效与结束状态 | 29 项受影响用例全部通过，包含三项定向复验 |
| HTTP、取消、读取注册表与资源发布 | 33 项受影响用例全部通过，包含 HTTP 用例的定向复验 |
| 工具目录与普通 MCP 查询 | 6 项 Nextest 通过 |
| 类型与生成 | 桌面编译、Buf lint、全部生成产物重复比对通过 |
| 边界与体积 | 命令、应用能力、MCP、模块、函数、测试布局检查通过 |
| 独立审查 | JSON 映射、会话生命周期、资源发布及取消复核通过 |

### 阶段零：Schema 基础设施

目标：让 Rust 与 TypeScript 能从同一份 Schema 生成类型，且不破坏现有构建与守卫。

工作内容：

- 新增 `buf.yaml`、`buf.gen.yaml`、`proto/toolchain.json`，固定本地生成器版本。
- 生成脚本为 `scripts/generate-proto.ps1`。
- 新增 `proto/meow/common/v1/identity.proto`、`proto/meow/common/v1/error.proto`、`proto/meow/evidence/v1/binding.proto`。
- 工作区 `Cargo.toml` 增加 `prost`。
- `crates/transport/Cargo.toml` 增加 `prost`。
- 生成 Rust 代码到 `crates/transport/src/proto/`，用常规 `mod` 声明。
- `frontend/package.json` 增加 `@bufbuild/protobuf`。
- 生成 TypeScript 到 `frontend/src/gen/proto/`。
- 增加生成一致性检查脚本 `scripts/check-proto-generated.ps1`。

新增文件：

- `buf.yaml`、`buf.gen.yaml`、`proto/toolchain.json`
- `proto/meow/common/v1/identity.proto`
- `proto/meow/common/v1/error.proto`
- `proto/meow/evidence/v1/binding.proto`
- `crates/transport/src/proto/mod.rs`
- `crates/transport/src/proto/meow/common/v1.rs`（由 `identity.proto` 与 `error.proto` 合并生成）
- `crates/transport/src/proto/meow/evidence/v1.rs`
- `frontend/src/gen/proto/**`
- `scripts/check-proto-generated.ps1`

修改文件：

- `Cargo.toml`：工作区依赖
- `crates/transport/Cargo.toml`
- `crates/transport/src/lib.rs`：声明 `pub mod proto;`
- `frontend/package.json`、`frontend/pnpm-lock.yaml`

验收条件：

- `buf lint` 通过。
- `buf generate` 后重新生成结果与提交内容一致，`scripts/check-proto-generated.ps1` 通过。
- Rust 侧 `cargo test -p transport` 通过，包含消息往返测试。
- 前端 `pnpm --dir frontend typecheck` 通过。
- `check-module-size.ps1` 与 `check-rust-function-size.ps1` 通过，生成文件未超过硬上限。
- 不新增平行协议 crate。

风险与处置：

- 生成文件可能超过 500 行：优先拆分 proto 文件；仍超出时按 4.1 节增加带期限的临时例外。
- 生成器版本漂移：生成脚本读取 `proto/toolchain.json` 并核对各个生成器版本。Schema 引入远程依赖时提交 Buf 生成的依赖锁文件。

### 阶段一：绑定类型与统一比对

目标：建立 `SourceBinding` 与统一比对入口，暂不改变任何读取行为。

工作内容：

- 新增 `crates/domain/src/structure/binding.rs`。
- 新增 `crates/source-kernel/src/source_runtime/read_scope/binding.rs`，提供 `binding_for_scope` 与 `require_match`。
- 新增 `crates/transport/src/binding.rs`，提供 `to_proto`、`from_proto`。
- 范围内部保存真实 `AcquisitionId`，修订号不作为采集标识。
- `crates/transport/src/errors.rs` 增加 `EVIDENCE_BINDING_CHANGED`。

新增文件：

- `crates/domain/src/structure/binding.rs`
- `crates/source-kernel/src/source_runtime/read_scope/binding.rs`
- `crates/transport/src/binding.rs`
- `crates/domain/tests/source_binding.rs`
- `crates/app-services/tests/binding_match.rs`

修改文件：

- `crates/domain/src/structure/mod.rs`：导出 `SourceBinding`
- `crates/source-kernel/src/source_runtime/read_scope.rs`：导出 `binding_for_scope`
- `crates/transport/src/lib.rs`：声明 `pub mod binding;`
- `crates/transport/src/errors.rs`：新增错误码

验收条件：

- `SourceBinding` 校验覆盖空字段、指纹格式、依赖排序与去重、依赖必须包含自身修订。
- `require_match` 在指纹、代次、依赖任一不等时返回 `EVIDENCE_BINDING_CHANGED`。
- `binding_for_scope` 返回的采集标识与修订记录一致。
- 只有 `transport` 与跨进程适配模块引用 `transport::proto`；领域与进程内业务传递普通 Rust 类型。
- `cargo test -p domain`、`cargo test -p app-services --test binding_match` 通过。
- 未修改任何现有读取路径的行为。

### 阶段二：能力边界与资源所有权

目标：让桌面与 MCP 只依赖能力接口，证据读取和导入资源由明确所有者管理。

工作内容：

- 新增 `ImportService`，收纳请求校验、证据集计划、重放判断、提交、事件组装和后台启动。
- 新增 `EvidenceService`，统一预览打开、读取、关闭和会话回收。
- 新增 `MountService` 与 `EmulationService` 的能力入口，封装读取范围、介质计划和会话状态。
- 将 Protobuf 转换迁入 `transport`，将范围比对迁入 `source-kernel`。
- 删除 `app-services` 中整模块 `pub use` 转发和桌面直接拼装资源的调用。
- 按实际跨 Crate 调用点建立存储读取能力入口，再收紧 `source-kernel` 的具体实现。

新增文件：

- `crates/app-services/src/import/mod.rs`
- `crates/app-services/src/import/service.rs`
- `crates/app-services/src/import/context.rs`
- `crates/app-services/src/import/planner.rs`
- `crates/app-services/src/import/submission.rs`
- `crates/app-services/src/evidence/mod.rs`
- `crates/app-services/src/evidence/service.rs`
- `crates/transport/src/binding.rs`

修改文件：

- `crates/app-services/src/lib.rs`
- `apps/desktop/src-tauri/src/commands/import/schedule/request.rs`
- `apps/desktop/src-tauri/src/commands/import/schedule/structure_queue.rs`
- `apps/desktop/src-tauri/src/commands/file_commands/viewer.rs`
- `apps/desktop/src-tauri/src/commands/file_commands/browse.rs`
- `apps/desktop/src-tauri/src/evidence_task_jobs/worker.rs`
- `crates/app-services/src/binding.rs`
- `crates/source-kernel/src/source_runtime/read_scope.rs`
- `crates/source-kernel/src/source_runtime/read_scope/binding.rs`
- `crates/transport/src/lib.rs`
- `apps/desktop/src-tauri/src/emulation_registry.rs`
- `apps/desktop/src-tauri/src/emulation_registry/media.rs`
- `apps/desktop/src-tauri/src/physical_mount_registry.rs`

删除文件：

- `crates/app-services/src/import_pipeline.rs`
- `crates/app-services/src/import_scheduler.rs`
- `crates/app-services/src/file_service.rs`
- `crates/app-services/src/source_runtime/mod.rs`
- `crates/app-services/src/mount_service.rs`
- `crates/app-services/src/binding.rs`

验收条件：

- 桌面命令不再直接调用 `import_pipeline`、`import_scheduler` 或预览会话内部函数。
- 只有 `transport` 与跨进程适配模块引用 `transport::proto`；领域与进程内业务传递普通 Rust 类型。
- 预览读取器、缓存、读取范围和租约只由能力所有者操作。
- `SourceReadScope` 保存真实采集标识，`EmulationEntry.source_resources` 持有已解析介质与读取范围。
- 转发文件删除后，调用方使用能力接口，编译通过。
- 受影响模块的导入、预览、挂载和仿真测试通过。
- `check-command-sql-boundary.ps1`、`check-stage4-service-boundary.ps1`、模块与函数体积守卫通过。

### 阶段三：校验分级与缓存

目标：把完整校验从高频读取路径移出，同时保持失效检测能力。

工作内容：

- `SourceReadScope` 增加 `validate_lease()`、`validate_cached()`、`validate_physical()`、`validate_full()`。
- 原 `validate()` 调用方直接迁移到职责对应的接口，删除原方法。
- `validate_epoch()` 继续负责提交回调中的物理身份与租约验证。
- `Generation.control` 保存控制连接及该连接的版本缓存；复用案件连接已有的 `data_version`。
- 具有外层范围保护的内部 reader 使用 `validate_lease()`；直接交付的 reader 保留范围验证。
- 逻辑块与缓存命中边界使用 `validate_cached()`，继续检测独立修改的 Manifest、seal 与物理文件。
- `capture_with_policy` 改为按来源收集一次元数据。
- `bind_nested_parent` 改为接收父级修订。

修改文件：

- `crates/source-kernel/src/source_runtime/read_scope.rs`
- `crates/source-kernel/src/source_runtime/read_scope/validation.rs`
- `crates/source-kernel/src/source_runtime/read_scope/reader.rs`
- `crates/source-kernel/src/source_runtime/read_scope/snapshot.rs`
- `crates/evidence-access/src/file_service/source_read/scope.rs`
- `crates/evidence-access/src/file_service/preview_runtime/prepared_source.rs`
- `crates/evidence-access/src/file_service/metadata/preview_sessions/open.rs`
- `crates/evidence-access/src/file_service/metadata/preview_sessions/range.rs`
- `crates/evidence-access/src/source_runtime/content/registered.rs`
- `crates/app-services/src/nested_evidence_service/register.rs`
- `apps/desktop/src-tauri/src/evidence_task_jobs/worker.rs`

验收条件：

- 来源修订变化时，会话内后续读取失败，已读缓冲区清零。
- 案件库与来源控制库任一版本变化都能被发现。
- 两个数据库版本未变化时不重复采集数据库快照或查询代次绑定；物理文件、Manifest 与 seal 的外部修改仍被发现。
- 同内容的新代次允许继续读取，目录身份变化使原范围失效。
- 工作连接独立维护数据库版本，物理失效与撤销状态仍共享。
- `cargo test -p source-kernel`、`cargo test -p evidence-access --test <受影响用例>`、`cargo test -p app-services --test nested_evidence` 通过。
- 现有 `check-stage4-service-boundary.ps1` 通过。

### 阶段四：Viewer 二进制传输

目标：桌面预览不再经过 JSON 数字数组。

工作内容：

- 新增 `proto/meow/viewer/v1/viewer.proto`。
- 生成 Rust 与 TypeScript 类型。
- 修改 `apps/desktop/src-tauri/src/commands/file_commands/viewer.rs`，保留三个业务命令名称。
- `viewer/codec.rs` 解码 Raw 请求，`transport::viewer` 转换请求与响应，业务调用使用 `EvidenceService`。
- 前端 `frontend/src/lib/api/files.ts` 增加二进制调用。
- `frontend/src/types/viewer.ts` 与 `frontend/src/hooks/use-hex-viewer-model.ts` 改为 `Uint8Array`。
- 删除原 JSON Viewer 消息、媒体 Base64 范围读取和前端 `number[]` 传输。

新增文件：

- `proto/meow/viewer/v1/viewer.proto`
- `crates/domain/src/evidence_io.rs`
- `crates/transport/src/viewer.rs`
- `crates/transport/src/proto/meow/viewer/v1.rs`
- `frontend/src/gen/proto/meow/viewer/v1/viewer_pb.ts`
- `apps/desktop/src-tauri/src/commands/file_commands/viewer/codec.rs`
- `apps/desktop/src-tauri/tests/unit/commands/file_commands/viewer_proto.rs`
- `crates/transport/tests/viewer_proto.rs`
- `frontend/tests/lib/api/viewer-protobuf.test.ts`

修改文件：

- `crates/transport/src/proto/mod.rs`
- `crates/app-services/src/evidence/service.rs`
- `crates/app-services/tests/evidence_capability.rs`
- `apps/desktop/src-tauri/src/commands/file_commands/viewer.rs`
- `apps/desktop/src-tauri/src/commands/file_commands.rs`
- `apps/desktop/src-tauri/src/command_handler.rs`
- `apps/desktop/src-tauri/src/command_registry.rs`
- `frontend/src/lib/api/commands.ts`
- `frontend/src/lib/api/files.ts`
- `frontend/src/types/viewer.ts`
- `frontend/src/hooks/use-hex-viewer-model.ts`
- `frontend/src/components/viewers/hex-viewer-model.ts`
- `frontend/src/features/files/hooks/use-file-viewer.ts`

验收条件：

- 请求体非 `Raw` 时返回 `EVIDENCE_RANGE_INVALID`。
- 二进制读取结果与原始 `Vec<u8>` 逐字节一致，测试覆盖 4 KiB、64 KiB、1 MiB。
- `uint64` 位置完整保留，单块上限为 `domain::evidence_io::MAX_FILE_RANGE_LENGTH`，数值为 1 MiB。
- 前端不再以 `number[]` 保存原始字节。
- 会话建立时返回绑定，读取响应回传 `source_revision`。
- Viewer Schema、真实文件读取与桌面 Raw 适配的定向 Nextest 通过，前端受影响测试通过。
- `check-command-sql-boundary.ps1` 通过，消息转换与业务执行按各自功能组织文件。

### 阶段五：MCP 会话复用

目标：连续读取同一文件不再重复建立预览会话。

工作内容：

- 新增 `proto/meow/mcp/v1/files.proto`，统一 MCP 文件工具的结构化输入输出。
- 删除 `McpHostReadFileRequestDto`、`McpHostFileChunkDto` 和手写编码枚举。
- 生成请求使用 `oneof target`，响应携带 `handleId`、完整 `sourceRevision` 与首次绑定。
- 新增 `forensics.close_file` 工具。
- 删除 `ReadSession::drop` 的逐调用关闭逻辑，改由注册表统一回收。
- 工具描述与参数校验同步更新。
- JSON 映射使用单个 `prost-reflect` 描述符池，JSON Schema 与描述符随同 Proto 生成并检查。
- 工具目录只初始化一次；已知工具判断和普通参数验证借用目录，不复制全部 Schema。
- 新建会话由待发布资源保护，取消、审计或编码失败时释放；成功交付后交由现有注册表管理。

修改文件：

- `proto/meow/mcp/v1/files.proto`
- `buf.gen.yaml`、`proto/toolchain.json`、`scripts/generate-proto.ps1`
- `crates/transport/src/proto_json.rs`
- `crates/transport/src/mcp_files.rs`
- `crates/transport/schema/meow-descriptor.bin`
- `crates/transport/schema/meow/mcp/v1/*.schema.json`
- `crates/transport/src/proto/mod.rs`
- `apps/desktop/src-tauri/src/mcp_host/execution/files_codec.rs`
- `apps/desktop/src-tauri/src/mcp_host/invocation.rs`
- `crates/domain/src/evidence_io.rs`
- `crates/evidence-access/src/file_service/preview_runtime/registry/sessions.rs`
- `crates/transport/src/dto/mcp_host.rs`
- `crates/app-services/src/mcp_host_service/read_file.rs`
- `crates/app-services/src/mcp_host_service/files.rs`
- `crates/app-services/src/mcp_host_service/catalog.rs`
- `apps/desktop/src-tauri/src/mcp_host/execution.rs`
- `crates/transport/tests/unit/dto/mcp_host.rs`

验收条件：

- 首次读取返回 `handleId`，后续读取复用同一会话。
- 连续读取同一文件只建立一次预览会话。
- 会话超时后读取返回 `EVIDENCE_SESSION_EXPIRED`。
- 显式关闭后读取返回 `EVIDENCE_SESSION_CLOSED`。
- 参数缺失或两者同时存在时返回校验错误，不做隐式回退。
- 受影响的消息转换、真实会话、HTTP 与取消定向 Nextest 通过。
- `check-stage5-regression-guard.ps1` 通过，验证 MCP HTTP、活动案件、staging 冲突和来源详情存储边界。
- MCP 工具的结构化输入输出由同一份 Schema 生成，未保留重复手写消息。
- 结束记录到期或来自其他案件的标识返回 `EVIDENCE_SESSION_INVALID`；记录数量、存活时间和活动会话都有上限。
- 待发布的新会话无法在取消后转为保留状态。

### 阶段六：全生命周期补齐

阶段六已经通过验收。`3f9d76f58` 保存内部 DTO 删除、业务调用方与跨语言协议迁移；`3232c27d7` 保存前端整数与查询修订处理，`35a270872` 保存任务取消与完成事务，`cadce5915` 保存完整文件引用验证，`c9a69c06d` 保存挂载内部读取校验成本修复，`9568be128` 保存运行事件所有权，`ac967bd5c` 保存注册表编码预算，`a21a1280d` 保存真实桌面任务与 MCP 验证，`5899c6e8a` 保存公开 LVM 生命周期和前端二进制验证。提交记录、生产编译、测试执行和能力验收分别记录。

当前代码覆盖文件引用、目录与搜索、Viewer 与提取、案件与来源、导入、分析、StructureRuns 与 Jobs、EvidenceTask 与 Nested、图谱、注册表、雕刻、摘要、恢复、挂载与仿真、报告、MCP 管理和事件。本节 C1—C6 的代码复核和受影响模块验证已经完成。

验收以同一份 Schema、同一份已解析输入、同一个资源所有者和已确认结果为依据。命令已经接收二进制请求，只能证明传输入口已修改。

#### 并行开发文件范围

| 区块 | 负责人 | 独占修改范围 | 交付目标 |
|---|---|---|---|
| A：注册表浏览 | `evidence_revision` | `domain/src/registry_browser.rs`；`analysis-core/src/registry_browser_service/**` 与其测试；`transport/src/registry_browser*` 与专属协议测试；`proto/meow/registry/browser/**`；桌面 `commands/registry_browser_commands/**`；前端注册表 API、业务类型、功能与专属测试 | 完整文件引用进入真实读取会话；来源修订与输入指纹分别表达；未知枚举报错；整数精度保持；旧消息删除 |
| B：雕刻与摘要 | `carving_digest_acceptance` | `domain/src/{carving,digest}.rs`；`app-services/src/carving_service*`；`evidence-access/src/digest_service/**`；EvidenceTask 中雕刻与摘要专属执行文件；两组 transport 适配器、Schema、桌面命令、前端调用与专属测试 | 复用任务业务模型；范围读取绑定来源；原生整数与字节保持；摘要指纹语义准确；真实任务路径覆盖原有测试 |
| C：图谱与证据跳转 | `graph_acceptance` | `domain/src/graph_query*`；`app-services/src/graph_service/**` 与专属测试；`transport/src/graph.rs`；`proto/meow/graph/**`；桌面图谱命令；前端图谱 API、业务类型、功能与测试；基础设施图谱的 provenance 提取和证据跳转文件 | 完整引用精确匹配；大整数保持精度；排队前固定案件；复用图谱业务模型；跨来源同号与不同代次不能相互替代 |
| D：公共协议与集成验收 | 主代理 | 公共 `lib.rs`、公共模块登记、生成文件、生成配置、共享任务适配与 worker、导入与事件公共链路、其余 DTO 清理、本文档与 Git 暂存提交 | 公共入口一致；Schema 可重复生成；剩余内部 DTO 删除；处理跨区块调用；执行生产编译与定向回归；逐批审查提交 |

表内 `crates` 路径均相对仓库的 `crates/`，桌面路径相对 `apps/desktop/src-tauri/src/`；前端路径相对 `frontend/`。任何跨区块修改由原负责人提供准确位置与接口需求，主代理确认文件归属后交付修改。相邻文件、同一 crate 和同一业务调用链均不自动扩大修改范围。

并行代理可以修改所属 Schema，禁止修改生成输出、公共登记和 Git 暂存区。所有 Cargo 编译、Nextest、生成器及全局格式化由主代理调度；本组无 mock 的纯 codec 前端测试可以独立执行。先完成的区块先接受审查；其依赖稳定后安排必要测试。

同一代理完成区块后可以领取下一组。当前任务如下：

| 负责人 | 当前区块 | 已交付并等待集成验证 |
|---|---|---|
| `evidence_revision` | 已交付 | MCP HTTP 的生成消息验证；真实桌面 RegistrySearch worker 用例；LVM 图谱跨语言二进制验证；171 项命令静态核对 |
| `carving_digest_acceptance` | 已交付 | 任务完成与取消事务；三项真实并发用例；注册表编码预算、精确续页、Unicode Hive 与协议长度验证 |
| `graph_acceptance` | 已交付 | 挂载和仿真内部租约读取；RAW/ext4 与 E01 计数验证；运行事件与 C1—C6 静态复核 |
| 主代理 | 最终验收与提交 | 共用运行观察与桌面事件接入；跨组审查；Nextest 调度；生成一致性、源码检查和文档 |

每次 Rust 编译前，主代理取得相关区块的稳定文件清单。编译使用的公共模块、Schema、生成目录及依赖业务类型在该次编译结束前停止编辑；没有完成稳定确认的区块继续开发，暂不进入构建队列。

#### 当前验收记录

| 项目 | 状态与依据 |
|---|---|
| 阶段六协议提交 | `fb5840914`、`08204b37a`、`057707a6a`、`e4c9ed810`、`3f9d76f58` 已存在；后续修复按独立批次提交 |
| 内部 DTO 清理 | 旧 `transport::dto` 入口、文件及引用已删除；进程内能力传递普通 Rust 类型。NTFS、图像结构与隐写直接复用原有解析报告 |
| 注册表、雕刻、摘要与图谱 | 完整文件引用、来源修订和独立输入指纹已经进入对应能力、会话及持久化；已通过所选真实文件／数据库与协议用例 |
| 外部格式 | MCP JSON-RPC、动态工具数据、已有配置和缓存格式及用户指定的前端摘要 ProtoJSON 持久化保持各自边界；结构化工具消息使用生成 Schema |
| Rust 协议验证 | 最终 20 个明确协议测试目标共 67 项 Nextest 全部通过，覆盖运行与 Jobs、六种证据任务、挂载、导入、来源、搜索、文件会话、图谱、谱系、注册表、MCP、Bolt、存储范围及错误 |
| 前端验证 | 65 个受影响测试文件中 64 个通过、1 个条件跳过，共 403 项通过、3 项跳过；236 个受影响文件 ESLint 通过；修复后的 `typecheck` 与生产 `build` 通过。条件跳过的真实 LVM 图谱随后以本轮 Rust 输出执行，1 项通过 |
| 集成生产检查 | `cargo check -p forensics-desktop --lib` 通过；前端 `typecheck` 与生产 `build` 通过 |
| Bolt 句柄与协议 | `containers-bolt` 的 `--lib`、`opened_file`、`go_bbolt` 共 9 项 Nextest 通过，1 项原有私有样本跳过；worker 构建通过。Unix 专属路径替换用例尚需 Unix 环境验证 |
| 公共错误 | `RpcError` 传递现有安全详情与建议；普通整数、64 位整数和字段存在性通过二进制适配验证 |
| Schema 生成 | Buf lint 与最终生成一致性检查通过；三个手写 namespace 入口继续接受正常源码规模检查 |
| 应用服务回归 | 首轮所选 63 项中的已确认失败按所属行为修复；谱系、MCP 和注册表日志最终一轮 23 项全部通过，新增负面用例保留严格回执绑定 |
| 嵌套与运行控制 | `nested_evidence` 和 `structure_run_control_service` 共 20 项 Nextest 通过 |
| 真实文件会话 | `file_service_real_test` 10 项全部通过，覆盖完整引用、原始字节、关闭、目录遍历、加密导出与目录分页 |
| 正式报告 | `report::tests::confirmed::` 8 项全部通过，覆盖显式与默认回执、未确认结果、确认失败、记录变化、历史代次与 GC 保留 |
| 目录到文件读取 | `catalog_evidence_reference` 5 项通过，包含两个来源同号记录各自读取／提取、目录版本变化拒绝和来源修订变化后的显式刷新 |
| 运行事件、内容索引和任务取消 | 三个受影响目标共 15 项通过，包含真实运行控制入口、排队取消、已提交序列、索引取消／恢复、任务取消与完成事务竞争 |
| 处理器执行前绑定 | `native_processing_service` 所选 4 项通过，取消、跨案件、错误 capture 与后续修订变化均在写入前拒绝 |
| 注册表编码预算 | `registry_browser_contract` 6 项通过；真实 Unicode 子键／值分页、损坏条目、重复请求与搜索超限用例通过；每个响应包含外层消息和游标的实际编码长度 |
| 搜索发布与效率 | `search_publication` 5 项和 `file_search_performance` 2 项通过；两个来源的页大小从 1 增至 500，解析次数均为 2、验证次数均为 4，点查询和扫描计数保持一致；旧 Schema 标记保持原值并拒绝读取 |
| 挂载与仿真读取效率 | 19 项通过，真实 RAW/ext4 与 E01 请求的内部读取次数增加时，范围校验固定在交付前后，修订失效继续拒绝并清空输出 |
| 后置分析回归 | `post_ready_analysis_warnings` 通过，保留已确认部分结果、显式重试、诊断 checkpoint 与运行事件验证 |
| 桌面真实调用链 | 71 项 Nextest 并行通过，包含 MCP HTTP、回放与报告幂等、Raw 事件、案件访问、RegistrySearch 实际 worker、关闭会话拒绝、任务取消及挂载／仿真状态 |
| 公开 LVM 生命周期 | 1 项真实后端用例通过，验证 2 个介质、3 个依赖、读取与提取、发布／恢复、来源修订变化、读取所有者释放、来源删除及案件关闭；输出 Protobuf 图谱由前端实际解码并验证 |
| 必要检查 | 命令 SQL、MCP、persistence-source、测试物理隔离边界检查通过；模块与函数规模检查通过，未增加基线；最终生成一致性检查通过 |
| 阶段六整体 | 通过；指定环境集成验证单列，阶段七与阶段八尚未开始 |

#### 验收顺序与交付凭据

| 顺序 | 工作 | 通过条件 | 记录内容 |
|---|---|---|---|
| R0 | 确认区块输出与文件归属 | 无重叠编辑；每组提供准确修改文件、Schema 变化与未完成事项 | HEAD、文件清单、负责人 |
| R1 | 公共类型与 Schema | 删除重复业务模型及旧 DTO；内部使用普通 Rust 类型；Buf lint 通过；生成输出与 Schema 一致 | `buf lint`、`scripts/generate-proto.ps1` 与 `-Check` 结果 |
| R2 | 生产调用链编译 | 受影响的库与桌面生产入口通过；修复实现所在位置的错误 | 执行命令、退出码、代码版本 |
| R3 | Rust 定向回归 | 协议转换及对应能力的真实文件／数据库测试通过；必要的失效、取消与案件切换场景得到验证 | Nextest 的明确 package、`--lib` 或 `--test` 目标与实际通过／失败／跳过数量 |
| R4 | 前端协议与使用路径 | 受影响的纯二进制 codec 与功能用例通过；类型检查、相关文件 ESLint、生产构建通过；大整数与原始字节保持精度 | 精确测试文件、命令、退出码 |
| R5 | 生命周期与效率 | 本节对应验收条件逐项有代码位置和已执行证据；查询或读取次数保持规定上限；未确认结果不能进入正式导出 | 条件编号、代码位置、测试名称或测量记录 |
| R6 | 审查与提交 | 主代理检查全部变更；暂存差异检查通过；每批包含对应 Schema、生成代码、适配、业务调用方和必要测试 | 提交号、覆盖范围、验证凭据、剩余项目 |

Windows 构建使用 Visual Studio 开发环境，`CARGO_BUILD_JOBS=1` 和 Nextest 的 `--build-jobs 1` 控制构建并发；同一时间只有一个 Cargo 编译进程。Nextest 的 `-j` 与 `--test-threads` 控制测试线程。工作区质量验收使用 `--test-threads 8`；`.config/nextest.toml` 为介质导入、重建和大型运行窗口设置来源内存组及线程权重，使高内存用例依次执行，普通用例继续并行。日常验收按受影响能力选择目标；显式提供 `--lib` 或 `--test <target>` 可以限制编译的测试目标。

测试范围按本次改变的行为确定。已经通过的检查仅在后续修改影响其证明范围时重跑。全工作区测试需要用户明确授权；修复后优先复验失败用例，逐项最新结果全部通过后开始全量验收。禁止减少断言以通过测试、引入 mock 代替真实能力、恢复旧包装入口及静默选择当前来源。生成一致性检查安排在 Schema 稳定后执行。

协议清理完成后的能力验收队列：

| 次序 | 完整调用链 | 必须补充的验证 |
|---|---|---|
| C1 | 目录／搜索到 Viewer／提取 | 多来源同号、修订与代次变化拒绝；每页固定输入与验证次数有界；实际文件字节一致 |
| C2 | 注册表、雕刻、摘要、Nested 与谱系 | 已验证引用进入读取会话和持久化；原始字节与整数精度；日志及派生父来源版本；取消、失效与实际二进制分页预算 |
| C3 | StructureRuns、Jobs、导入与任务事件 | 案件访问在排队前取得；运行引用与 attempt 一致；正式进度输入具有真实发送者；任务持久化及取消完成 |
| C4 | 挂载、物理挂载与单盘／组合仿真 | 已解析计划、reader、会话、持久化记录的版本一致；来源失效后拒绝读取；真实 Bolt worker 可用 |
| C5 | 分析发布、制品／时间线、报告与 GC | 已确认与暂存代次明确区分；报告选择已发布回执和对应代次；确认事务及回收保留；查询只读且在既定预算内完成 |
| C6 | 前端、MCP 与公共错误 | 类型检查、受影响功能用例、生产构建；MCP 标准输出及会话；业务错误保留安全详情、恢复建议和分类 |

当前 C5 的正式报告确认发布 8 项与所选时间线投影查询均已有通过记录。范围读取事实的生产者版本来自实际活动，证明策略来自实际读取回执；执行链接严格核对相同范围、策略、来源与代次。活动调度策略不能替代读取证明策略，已有负面回归验证拒绝该替换。

**注册表返回预算**：`RegistryPageSizing` 传递普通 Rust 函数指针；`transport::registry_browser::sizing` 使用生成消息的 `encoded_len()` 测量。子键和值页累计每条记录及诊断的编码长度，coverage、游标和外层响应一并计算；超过 4 MiB 时在首条未返回记录处续页。搜索保持现有最多 512 条命中和完整性语义，完整响应超限返回 `registryResponseTooLarge`。Hive 发现页在发布游标前检查编码长度；同一个旧游标可以使用更小的 `limit` 重试。

**运行事件所有权**：`execute_validated_and_publish` 统一建立一次观察者，覆盖等待、实际处理和结果发布。初始快照在处理前同步发送；初始化失败返回错误。处理完成后读取尾页并等待观察者结束。post-import 复用同一入口；桌面 start、cancel、retry 复用案件所属的发送者。通知失败不改写已经提交的运行结果，重新连接可以从持久化序列继续读取。

**任务终态事务**：EvidenceTask 完成使用 `Immediate` 事务，在读取任务状态前取得写入资格。取消请求与完成按数据库事务顺序生效；任务已经产生的成功结果、实际取消结果或其他执行错误分别写入对应终态。任务结果与所属 Job 同时提交；重复取消保持终态和结果不变。

协议目标与桌面生产入口已经完成本轮复核和自动验收。171 项实际注册命令均使用 Raw Protobuf 请求与响应；事件使用 Raw Channel；生产端没有 `transport::dto` 或旧 `apiClient.request` 调用。命令数量取自 `command_handler.rs`，涵盖宏生成命令。Unix 路径替换、Dokany、提权 iSCSI 和 VMware 客体启动属于指定环境的集成验证；本轮 Windows 自动验收保留其明确跳过状态，使用实际 reader、来源变更、缓存、块提供器与公开 LVM 计划验证协议行为。没有执行全工作区测试。

最终执行凭据保存在仓库忽略目录 `.codex-tmp/`。可复用结果在本文记录通过条件与数量；本轮重点记录如下：

| 区块 | 日志文件 | 结果 |
|---|---|---|
| C1 目录引用 | `stage6-c1-catalog-final.log` | 5 项通过 |
| C1／C2 搜索与注册表 | `stage6-registry-search-services-final.log` | 目录变化拒绝 1 项及五个集成目标 14 项通过 |
| C2 注册表协议 | `stage6-registry-budget-final.log` | 6 项协议通过；后续分析核验以重验日志为准 |
| C2／C3 内容索引、任务与事件 | `stage6-events-index-cancel-final.log` | 15 项通过，1 项子进程入口按既有方式跳过 |
| C3 原输入 | `stage6-processing-binding-final.log` | 4 项通过 |
| C3 控制／后置分析 | `stage6-observed-run-regression.log`、`stage6-post-ready-recheck.log` | 控制 11 项与后置分析 1 项通过；1 项私有 E01 用例跳过 |
| C4 读取边界 | `stage6-mount-bounded-final.log` | 19 项通过 |
| C4／C6 公开 LVM | `stage6-lvm-protobuf-final.log`、`stage6-lvm-frontend-final.log` | Rust 1 项与前端 1 项通过 |
| C6 桌面 | `stage6-desktop-parallel-final.log` | 71 项通过 |
| C6 前端 | `stage6-changed-frontend-final.log`、`stage6-final-frontend-typecheck.log`、`stage6-frontend-final-build.log` | 403 项通过，类型与生产构建通过 |
| Schema | `stage6-final-proto-generated.log` | 生成文件与 Schema 一致 |

每个批次按照 R0—R6 提供证据。本轮必需的功能与自动验证已经完成，指定环境验证独立记录。阶段七的压缩实验和阶段八的治理工作分别遵循各自范围。

目标：把绑定传到查询、搜索、图谱、挂载、仿真、报告与能力矩阵。

工作内容按边界分为八组。

**文件浏览**

- 新增 `proto/meow/evidence/v1/reference.proto`、`proto/meow/evidence/v1/catalog.proto`，复用领域 `EvidenceRef::file` 与 `GenerationRef`，不新增同义领域引用类型。
- 修改 `proto/meow/viewer/v1/viewer.proto`：删除 `file_id` 并保留其字段号与名称；打开请求使用必需的 `file_ref` 和可选的 `expected_session_binding`。
- 新增 `crates/transport/src/evidence_reference.rs`；修改 `crates/transport/src/viewer.rs`、`lib.rs` 与 `src/proto/mod.rs`，提供严格的生成消息与领域引用转换。
- 重新生成 `crates/transport/src/proto/meow/evidence/v1.rs`、`viewer/v1.rs` 与 `frontend/src/gen/proto/meow/evidence/v1/{reference,catalog}_pb.ts`、`viewer/v1/viewer_pb.ts`。
- 修改 `crates/source-kernel/src/source_runtime/namespace_snapshot.rs`、`read_scope/binding.rs`：从现有目录快照派生 `GenerationRef`，提供来源修订与目录代次比对，文件会话 fingerprint 比对保持独立。
- 修改 `crates/evidence-access/src/file_service/metadata/source_routing/{browse,file_page,shared}.rs`、`metadata/preview_sessions/open.rs`：按已验证引用读取目录与文件，复用现有路由和 reader 所有权。
- 修改 `crates/app-services/src/evidence/service.rs`、`apps/desktop/src-tauri/src/commands/file_commands/{browse,viewer}.rs`：能力入口接收完整文件引用，删除只传文件 ID 的打开入口。
- 修改 `crates/transport/src/dto/files.rs`，将迁移消息转为 Schema 生成类型并删除重复手写类型。
- 修改 `frontend/src/lib/api/files.ts`、`types/{files,viewer}.ts`、`features/files/hooks/{use-file-preview,use-file-viewer,use-file-extraction}.ts`，传递生成引用类型并按目录版本隔离查询与会话。
- 扩充 `crates/transport/tests/viewer_proto.rs`、`crates/app-services/tests/evidence_capability.rs` 与浏览定向测试，验证引用转换、过期拒绝与会话释放。

**搜索**

- 新增 `proto/meow/search/v1/search.proto`，命中携带必需的 `evidence_ref`；生成 `crates/transport/src/proto/meow/search/v1.rs` 与 `frontend/src/gen/proto/meow/search/v1/search_pb.ts`。
- 修改 `crates/persistence-source/src/runtime/search_marker.rs`：增加 `catalog_generation: GenerationRef`，保留独立索引代次与输入修订，信封版本升到 2。
- 修改 `crates/import-core/src/import_analysis/search_phase.rs`、`search_metadata_projection.rs`：固定构建实际目录引用并传到发布记录，发布前验证原输入。
- 修改 `crates/app-services/src/search_service/publication.rs`、`case_search.rs` 与 `case_search/{source,buffer,cursor}.rs`：读取已验证发布输入，比较实际查询 session 身份，按相同目录引用构造命中和游标。
- 修改 `crates/transport/src/dto/search.rs`，迁移后删除重复手写消息；生成类型只在适配与前端 API 边界使用。
- 修改 `frontend/src/lib/api/search.ts`、`types/search.ts`、`features/search/{use-search-preview-model,use-search-workspace-model}.ts`：保留并传递命中引用，不通过文件 ID 查询当前版本补全引用。
- 扩充索引发布、搜索覆盖、游标及搜索到 Viewer 的真实文件定向测试。

**图谱**

- `crates/app-services/src/infrastructure_graph_service/provenance.rs`
- `crates/transport/src/dto/infrastructure_graph.rs`
- `frontend/src/features/infrastructure/model/use-cluster-workspace-model.ts`

**挂载与仿真**

- `crates/source-reconstruction/src/mount_service/open.rs`
- `crates/source-reconstruction/src/mount_service/filesystem_factory.rs`
- `crates/source-reconstruction/src/mount_service/physical.rs`
- `crates/source-reconstruction/src/mount_service/emulation.rs`
- `apps/desktop/src-tauri/src/physical_mount_registry.rs`
- `apps/desktop/src-tauri/src/emulation_registry/media.rs`
- `apps/desktop/src-tauri/src/emulation_registry/media_materials.rs`

**分析与报告**

- 修改 `crates/structure-runtime/src/native_processing_service.rs` 与 `native_processing_service/admission.rs`：请求接收 `capture` 和 `scope`，执行前比较实际 capture，删除修订重查与独立来源 ID 输入。
- 修改 `crates/structure-runtime/src/native_processing_service/{execution,artifacts,android,search,search_content,record_sets}.rs`：从 `ProcessingInput` 使用已验证的案件与来源身份，复用其 scope 和 publication lease。
- 修改 `crates/structure-runtime/src/structure_runtime/native_processing/execute.rs`：同一范围同时进入处理器与 `snapshot_session`，保留后置修订、输出预算与 proof 校验。
- 修改 `crates/structure-runtime/src/native_processing_service/publication.rs`、`crates/import-core/src/import_pipeline/capability.rs`：将 `NativeProcessingResult.manifest.generation` 写入现有能力结果，沿用 `completion_fence::commit_success` 的成功事务。
- 修改 `crates/persistence-sqlite/src/repositories/source_capability_repo.rs`，新增 `crates/persistence-sqlite/src/migrations/scripts/0093_capability_result_generation.sql` 并登记到 `migrations/runner.rs`：增加 `result_generation_name`，结果回执与制品代次字段一起保存和查询。
- 修改 `crates/persistence-sqlite/src/repositories/structure_receipt_repo`、`structure_activity_repo.rs` 与 `evidence_lineage_repo/receipts.rs`：提供正式报告需要的成功活动关联查询，复用精确回执解析。
- 修改 `crates/persistence-sqlite/src/repositories/evidence_lineage_repo/snapshot_evidence/analysis.rs` 与所属公开入口：复用 collection 验证器，提供单独验证制品集合的必要接口。
- 修改 `crates/persistence-source/src/runtime/mod.rs`、`control/generation.rs`：增加来源所属的按代次只读打开，复用现有路径校验、连接和 storage handle。
- 修改 `crates/persistence-source/src/publication/analysis_gc.rs` 与 `analysis_gc/retired.rs`：既有回收流程保护能力已发布结果引用的代次，检查回收意图继续执行时的保留条件。
- 修改 `crates/app-services/src/report/{mod,document,lineage,export,error}.rs`：能力输入接收领域 `ReceiptRef`，固定已确认结果，按其 `manifest.generation` 读取，单次扫描验证制品集合，封存所选回执与实际代次。
- 新增 `proto/meow/report/v1/report.proto`，在 `proto/meow/evidence/v1/reference.proto` 中补齐共享 `ReceiptRef`。报告请求使用 `analysis_receipts`；生成 `crates/transport/src/proto/meow/report/v1.rs` 与 `frontend/src/gen/proto/meow/report/v1/report_pb.ts`，更新共享引用生成文件和模块登记。
- 修改 `crates/transport/src/commands/report_export.rs`、`dto/{reports,report_export,report_document}.rs` 及报告适配入口，迁移后删除重复手写传输消息；前端 `lib/api/reports.ts`、`types/reports.ts` 与 `features/reports/use-reports-workspace-model.ts` 传递生成引用。
- 修改 `apps/desktop/src-tauri/src/commands/report_commands.rs`：转换生成请求后调用报告能力，内部业务操作保持 Rust 类型传递。
- 扩充 `crates/import-core/tests/native_processing_service.rs`、`crates/structure-runtime/tests/unit/structure_runtime_native_processing.rs`、`crates/persistence-source/tests/snapshot_analysis_results.rs`、`crates/persistence-sqlite/tests/source_capability_repo.rs` 及分析 GC 定向测试。Runtime 私有实现验证使用 `--lib` 和对应测试名称过滤。
- 修改 `crates/app-services/tests/unit/report/{mod,lineage}.rs` 与 `tests/report_export_acceptance.rs`：夹具通过真实 Runtime 成功事务发布分析结果；覆盖未确认代次不可见、所选回执、记录摘要和来源变化。
- 保留并运行 `crates/analysis-core/tests/unit/analysis_service/extraction/native_output.rs` 的代次切换、控制提交与失败清理用例。

**能力矩阵**

- `crates/transport/src/dto/capability.rs`
- `crates/app-services/src/capability_service.rs`

**控制命令与事件**

- 按案件、来源、导入、能力、分析、搜索、图谱和报告的业务边界补齐 Schema；生成消息只在桌面适配层与前端 API 层使用。
- 每个 Tauri 业务命令分别接收 Raw 请求并返回 Protobuf 结果或错误消息，删除对应 Serde 输入输出。
- `subscribe_events` 注册 `Channel<InvokeResponseBody>`，`unsubscribe_events` 释放对应订阅；同一个频道发送生成的 Protobuf 事件。`EventStreams` 只有一个主窗口订阅所有者，替换订阅、发送失败、显式取消订阅和应用退出均释放原所有者。前端 EventBus 负责一次解码；回调异常结束当前订阅并交付原错误。
- 修改 `crates/transport/src/events`、桌面事件发送器、`frontend/src/lib/events/bus.ts` 及各能力 API；保留业务主题名称及案件、来源、attempt 归属。
- 每个消息迁移同时删除重复 Rust DTO、TypeScript interface 及旧 JSON 路径。

**派生来源**

- `crates/app-services/src/nested_evidence_service/register.rs`

验收条件：

- 文件浏览行和搜索命中均携带通过 `EvidenceRef::file` 构造的完整引用，包含来源修订、目录代次身份与本地记录 ID，目录和索引计数相同不能替代身份验证。
- Viewer 打开必须提供 `file_ref`；缺失消息、非文件种类、跨案件引用及无效本地 ID 均拒绝，旧 `file_id` 入口与对应前端调用已经删除。
- 来源目录引用与文件会话绑定分别验证：目录引用比较来源修订与目录代次；`expected_session_binding` 只精确比较 Viewer 返回的同一文件范围 binding，目录范围 fingerprint 不进入该字段。
- 来源修订或目录代次变化后，原引用打开预览或提取均返回 `EVIDENCE_BINDING_CHANGED`，不转读当前版本；显式刷新必须先取得新目录引用。
- 同一目录版本下的逻辑文件或归档改写导致旧文件会话 binding 验证失败，新建失败会话被释放；未改写的文件可以显式验证原 binding。
- 索引构建、发布记录、实际查询 session 和命中引用使用同一目录输入；输入在构建或发布期间变化时拒绝发布，不在提交阶段补取当前修订。
- 搜索与分页同时固定目录引用、索引代次、schema 和 opstamp，任一身份变化均拒绝续页；旧版搜索标记不能读取或自动迁移。
- 每个来源每页解析一次发布输入，在入口与返回边界各验证一次原输入；每条命中不增加数据库查询、目录全表扫描或原始字节读取。定向计数器应验证页大小从 1 条增加至 500 条时解析与验证次数保持不变。前端生成引用中的 `uint64` 保持 `bigint`，查询键使用精确十进制字符串。
- 图谱证据跳转比较案件、来源、修订、目录代次与本地文件记录标识；同号文件和其他目录版本不能相互替代。
- 逻辑挂载读取经过范围包装，来源失效后读取失败。
- 物理挂载与仿真会话在绑定失效后拒绝继续使用。
- 组合仿真的预检计划与打开介质逐项一致。
- `NativeProcessingRequest` 必须携带同一次已解析 capture 和 scope；错误采集标识、错误来源修订或不匹配范围在任何处理写入前被拒绝，既有数据保持原值。
- Runtime 与处理器共享原范围，入口不重新查询当前修订或重新建立范围；执行后的修订、目录、输出代次、取消与 publication fence 验证仍然有效。
- 正式报告显式选择与缺省选择均得到已确认 `ReceiptRef`。缺省从能力已发布结果选择，成功活动、attempt、owner、来源修订、结果摘要与回执全部一致。
- 仅有结果信封、回执正文或已切换的当前 Fjall 代次时，不能导出该次分析；确认事务失败后，该结果不能成为正式报告输入。
- `AnalysisResultRef.generation_name` 保持结果存储语义；报告实际打开 `NativeProcessingResult.manifest.generation`，跨来源路径、错误名称和缺失代次均被拒绝。
- 来源、attempt 或回执不符时不能替换报告输入；明确选择的代次不可用时返回错误，禁止改读当前代次。
- 报告固定输入包含所选回执及实际制品引用，记录保留来源修订、结果摘要、制品代次和报告摘要；封存事务复核原输入，失效时不发布文件和完成记录。
- 制品数量、修订与完整 collection 摘要均与已确认结果一致；修改任意制品导致验证失败。章节过滤不缩小集合验证范围，制品分页扫描次数保持一次。
- `SourceCapabilityRow.result_generation_name` 与其结果回执在同一成功事务提交；GC 保留已确认代次及正在读取的代次，不再被保留的代次通过原有流程回收。
- 能力矩阵返回结果回执与来源修订。
- 桌面控制命令、业务错误与任务事件使用 Schema 生成消息；不存在原有 JSON 业务传输入口。
- 每个受影响 crate 的定向测试通过。
- 相关守卫脚本通过。

### 阶段七：压缩实验

目标：用实测数据判断是否需要传输压缩。

工作内容：

- 新增压缩标记与分块压缩适配，默认 `Identity`。
- 只接入 LZ4 一种算法。
- 增加对照基准：JSON 数字数组、Raw IPC、Raw IPC 加 LZ4。

新增文件：

- `crates/app-services/src/transport_compression.rs`
- `scripts/run-transport-benchmark.ps1`
- `docs/transport-compression-baseline.md`

验收条件：

- 压缩与解压逐字节还原。
- `offset` 表示原始偏移，摘要针对原始字节。
- 基准覆盖 4 KiB、64 KiB、256 KiB、1 MiB、4 MiB，样本包含随机字节、全零、文本、NTFS 元数据、RAW 块、E01 解压块、已压缩图片。
- 只有 p95 延迟改善或带宽明显下降且 CPU 与内存不超预算时，才允许把压缩设为可选项。
- 默认路径保持 `Identity`。

### 阶段八：文档与治理收尾

目标：让文档、Schema 与守卫脚本保持一致。

工作内容：

- 更新 `docs/ipc-event-contract.md`，说明命令的二进制入口与 Raw Channel 事件。
- 更新 `docs/mcp-security-model.md`，说明 MCP 会话复用与关闭工具。
- 更新 `docs/expected-json-contract.md`，说明 MCP 映射、插件与持久化 JSON 的适用边界。
- 新增 `docs/proto-schema-policy.md`，记录字段编号、保留与版本规则。
- 更新 `docs/documentation-index.md` 的文档入口。
- 在 `.gitignore` 白名单中登记需要进入版本库的文档。

验收条件：

- `scripts/check-doc-drift.ps1` 通过。
- `scripts/check-doc-archive.ps1` 通过。
- 文档与 Schema 无冲突描述。

## 13. 验收总表

**正确性**

- 同一会话内来源修订变化时，后续读取失败。
- 读取过程中失效，不返回未验证的部分数据。
- 搜索与分页不能跨修订续页。
- 导出记录实际使用的来源修订与代次身份。
- MCP 会话超时后不能继续读取。
- 取消后不继续读取后续数据块。
- 二进制读取与原始字节逐字节一致。
- 不因错误自动切换到其他来源或代次。

**性能**

- 桌面 Viewer 不再把原始字节序列化为 JSON 数字数组。
- 前端不以普通数组长期保存原始字节。
- MCP 连续读取同一文件只建立一次会话。
- 高频 `Read::read` 不再执行完整快照与清单校验。
- 会话数、块大小、缓冲区均受上限约束。

**结构与治理**

- `domain` 不依赖 Prost。
- 不新增平行协议 crate。
- 生成代码可重复生成且一致。
- 模块与函数体积检查通过。
- 命令模块不超过 200 行。
- 依赖方向检查通过。
- `app-services` 不再通过整模块转发公开内部实现。
- 能力调用方不需要构造读取器、缓存、数据库连接与发布租约的组合。
- 资源释放只有明确的所有者负责，关闭、超时、取消与案件退出走同一条生命周期路径。
- 只有 `transport` 与 IPC 适配可以引用生成的 Protobuf 类型。

## 14. 测试位置

| 改动 | 测试位置 |
|---|---|
| 绑定结构与校验 | `crates/domain/tests/source_binding.rs` |
| Protobuf 往返 | `crates/transport/tests/proto_roundtrip.rs` |
| 绑定比对 | `crates/app-services/tests/binding_match.rs` |
| 校验分级 | `crates/source-kernel/tests/unit/source_runtime_lease.rs` |
| 预览范围读取 | `crates/evidence-access/tests/unit/file_service` |
| Viewer 二进制 | `crates/transport/tests/viewer_proto.rs`、`apps/desktop/src-tauri/tests/unit/commands/file_commands/viewer_proto.rs` |
| MCP 会话 | `crates/app-services/tests/mcp_host_files.rs`、`crates/app-services/tests/mcp_host_files/session.rs` |
| 搜索标记 | `crates/app-services/tests/content_index.rs` |
| 分析执行前绑定 | `crates/import-core/tests/native_processing_service.rs`、`crates/structure-runtime/tests/unit/structure_runtime_native_processing.rs`（`--lib` 过滤） |
| 分析基线身份与集合完整性 | `crates/app-services/tests/analysis_baseline_identity.rs`、`crates/app-services/tests/plugin_runtime_confirmation/integrity.rs`（由 `plugin_runtime_confirmation` 测试入口登记） |
| 固定快照与目录身份 | `crates/persistence-fjall/tests/verified_generation_clone.rs` |
| 插件运行确认与资源 | `crates/app-services/tests/plugin_runtime_confirmation.rs`、`crates/app-services/tests/plugin_runtime_confirmation/empty_generation.rs`、`crates/app-services/tests/structure_analysis_resources.rs` |
| 确认代次与 Linux 缓存复用 | `crates/app-services/tests/analysis_generation_reuse.rs` |
| 分析结果与代次 | `crates/persistence-source/tests/snapshot_analysis_results.rs`、`crates/analysis-core/tests/unit/analysis_service/extraction/native_output.rs` |
| 同代次元数据发布保护 | `crates/analysis-core/tests/unit/analysis_service/extraction/native_output_{metadata,publication,snapshots,staging}.rs`（由 `--lib` 登记） |
| 分析、时间线和搜索顺序 | `crates/structure-runtime/tests/unit/structure_native_processing_order.rs`（由 `--lib` 登记） |
| 事务内谱系依赖验证 | `crates/persistence-sqlite/tests/support/lineage_projection_validation.rs`（由 `evidence_lineage_repo` 登记） |
| 集合计划路径与成员身份 | `crates/source-reconstruction/tests/unit/cluster_service.rs`、`crates/persistence-sqlite/tests/linux_import_set_repo.rs` |
| 来源代次发布与句柄释放 | `crates/persistence-source/tests/generation_publication.rs`、`crates/persistence-source/tests/source_connections.rs` |
| 准备请求与任务终态 | `crates/app-services/tests/evidence_task_protocol.rs`、`crates/app-services/tests/evidence_task_protocol/cancellation.rs` |
| 案件凭证与生命周期资格 | `apps/desktop/src-tauri/tests/unit/state/case_access.rs`、`apps/desktop/src-tauri/tests/unit/state/case_database.rs`、`apps/desktop/src-tauri/tests/unit/state/case_lifecycle_admission.rs` |
| 导入私有实现 | `crates/import-core/tests/unit/{staging_merge,staging_partition_root,staging_schema,catalog_partition_identity,android_sparse_import}.rs`（`--lib` 过滤） |
| Runtime 私有索引与执行 | `crates/structure-runtime/tests/unit/{structure_runtime_frontier,structure_runtime_dag,structure_analysis_inputs,structure_runtime_publication_race}.rs`（`--lib` 过滤） |
| Runtime 原生集成 | `crates/structure-runtime/tests/native.rs` 登记 `tests/native/` 的26个主模块、87项用例；使用 `--test native -E 'test(<完整模块名>::)'`，私有样本与子进程辅助保留各自的 `ignore` 属性 |
| 窗口恢复与失效资源释放 | `crates/structure-runtime/tests/native/structure_runtime_window/recovery.rs`（由 `native` 登记） |
| 能力结果与代次保留 | `crates/persistence-sqlite/tests/source_capability_repo.rs`、`crates/persistence-source/tests/unit/analysis_gc_intent.rs` |
| 报告已确认输入 | `crates/app-services/tests/unit/report`、`crates/app-services/tests/report_export_acceptance.rs` |
| 嵌套来源 | `crates/app-services/tests/nested_evidence.rs` |
| 挂载与仿真 | `crates/source-reconstruction/tests/unit/mount_service` |
| 前端二进制 | `frontend/tests/lib/api/viewer-protobuf.test.ts` |
| 插件 Protobuf 请求与共享运行引用 | `crates/transport/tests/plugin_run_protocol.rs`、`frontend/tests/plugin-run-protocol.test.ts` |
| 前端图谱跳转 | `frontend/tests/features/infrastructure` |

## 15. 风险与处置

| 风险 | 处置 |
|---|---|
| 生成代码触发体积守卫 | proto 切小；必要时使用带期限的临时例外 |
| Rust 与 TypeScript 生成不一致 | 固定生成器版本，CI 重新生成比对 |
| `uint64` 精度丢失 | TypeScript 保持 `bigint` |
| 字段编号错误 | Buf 兼容检查，删除字段使用 `reserved` |
| DTO 双轨长期存在 | 每阶段明确旧类型删除条件 |
| MCP JSON 映射差异 | 使用 Protobuf JSON 规范，不随意 serde |
| 缓存掩盖外部修改 | 只在 8.2 节前提全部成立时缓存清单身份 |
| 处理器输入与 Runtime 输入分别解析 | 传递同一个 capture 与 scope，执行前比较采集身份，保留有效后置验证 |
| 报告读取尚未确认的分析输出 | 从成功活动与能力已发布结果解析 `ReceiptRef`，核对原回执后固定输入 |
| 目录身份、结果位置与制品代次混用 | 目录身份使用 `GenerationRef`，结果位置保留 `AnalysisResultRef.generation_name`，制品使用 `NativeProcessingResult.manifest.generation` |
| 已确认分析代次被提前回收 | 同一成功事务保存 `result_generation_name`，既有 GC 保留该代次，读取期间复用原连接与 handle 所有权 |
| 所选历史分析代次已回收 | 返回明确不可用错误，保持所选回执，不选择当前代次补足 |
| 报告集合验证增加重复全表读取 | 复用原 collection 验证器，在一次有界制品分页中完成完整集合验证与章节汇总 |
| 命令层膨胀 | 编解码与转换放在 `transport` 或桌面命令所属的私有适配模块，应用能力使用普通 Rust 类型 |
| 压缩收益不成立 | 默认关闭，按基准结果决定 |
| 能力入口退化为转发 | 删除转发文件，保留真实业务校验和资源所有权 |
| 可见性收紧造成大量编译错误 | 按调用点建立能力入口，不恢复整模块 `pub use` |
| 上下文对象膨胀 | 按能力拆分依赖，不引入全局依赖容器 |
| Trait 数量增加 | 普通内部调用继续使用函数 |

## 16. 未纳入范围

- 插件 ABI 升级。
- 移动端 Raw IPC 适配。
- gRPC 与 Tonic。
- 跨案件证据引用。

## 17. 生产调度并行规则

具体实现、资源所有权和验收要求见 [Analysis Extraction Scheduling](analysis-extraction-scheduling.md)。

| 执行阶段 | 调度规则 | 发布条件 |
|---|---|---|
| 来源分析 | 按案件与来源取得执行所有权，独立来源并行申请现有资源预算 | 固定输入范围及代次比较通过 |
| 候选读取与解析 | 工作线程持有读取会话，独立读取图片、浏览器数据库及插件伴随输入 | 保留原来源身份、大小和加密状态检查 |
| 原生记录写入 | 使用 Fjall 原子批量写入，写入键进入现有事务冲突历史 | 记录、索引和批次回执原子提交 |
| 活动完成准备 | 工作线程准备输出检查点与谱系页面，协调线程执行成功事务 | 同一事务保存活动、回执、检查点及发布意图 |
| 谱系发布 | 每次协调循环处理一个页面，随后继续调度独立活动 | 完成发布后启用后续活动，页面间复用验证缓存 |
| 案件投影 | 来源处理队列之外的案件协调任务等待生产者，开始计算时申请预算 | 来源处理结束，案件任务身份有效 |
| 多来源时间线重建 | 依据可用逻辑处理器数量维护有界请求集合 | 每项来源任务与最终案件投影完成 |

原始证据只读、固定版本、取消、资源许可、恢复和成功回执规则继续适用。
谱系页面使用缓冲批次，最终清单同步持久化页面后才允许提交发布意图。
运行输入与等待顺序应用的结果分别计算占用；已完成计算释放执行名额，保留结果持续计费。
全量验证在修复提交之后执行，受影响验证与全量结果分别登记。

## 生产链路补充：案件身份、删除与恢复

- 桌面文件树与文件搜索请求都携带明确的案件 ID。文件搜索在桌面 IPC 使用 `CaseSearchFilesRequest` 封装 `SearchFilesRequest`，MCP 的工具输入不变。桌面入口在提交后台任务前绑定案件快照，查询持有该快照的访问租约；前端缓存也使用同一请求的案件 ID。
- 数据源删除以案件数据库事务提交为业务终态。如托管存储暂未清完，返回 `DataSourceDeleted.cleanup_pending`，保持数据源已删除，前端按成功路径刷新投影并另显清理告警；只有事务未提交的失败才恢复旧数据源可用性。
- 案件打开后的投影与能力恢复借用已绑定的写会话；独立任务在工作线程建立自己的会话。受控重试不得越过上一尝试尚未恢复的发布回执。
- 全局设置与应用日志通过 `app-services` 根门面公开，由内部 `application` 模块组织；案件分析概况走 `analysis` 门面。MCP 文件提取从同一案件写上下文派生目的地解析所用的读视图，不再由调用者配对两套数据库上下文。
