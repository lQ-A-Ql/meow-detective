# Meow Detective 模块封装、架构健康度与数据流协议修复方案（CodeGraph 修订版）

> 审计对象：`lq-a-ql/meow-detective`（Rust 55 个 workspace crate；前端 `frontend/src` 与 Tauri 2 桌面壳层）
> 审计日期：2026-12-15（经 CodeGraph 全仓符号与依赖图核验修订）
> 交付性质：可执行重构规格与分阶段验收标准

## 1. 审计总评与核心结论

当前仓库处于**“底层与前端高度健康、治理工具完善，但后端中层封装与依赖边界存在结构性债”**的状态：

- **健康资产（必须保持）**
  - `crates/domain` 零内部 crate 依赖；`crates/plugin-api` 零外部/内部依赖；`crates/evidence-core` 与 `crates/artifacts-core` 仅向上依赖 `domain`。
  - 全仓 `#[tauri::command]` 已 100% 统一返回二进制 Protobuf（`tauri::ipc::Response`），无遗留 JSON command。
  - `rust-module-size-baseline.csv` 与 `rust-test-layout-baseline.csv` 均已清零；`check-module-size.ps1` 与 `check-rust-function-size.ps1` 强制单文件 `<= 500` 行、`lib.rs`/`mod.rs <= 200` 行、生产函数 `<= 100` 行。
  - 前端 `frontend/src` 通过 `check-frontend-architecture.ps1` 与 `check-frontend-ui-boundary.ps1` 强制 feature barrel (`index.ts`)、禁止 feature 间循环依赖、禁止在页面/feature 中使用原生 HTML 表单控件。
- **核心结构性问题（本次修复靶点）**
  1. **[P0] 持久层实现泄漏**：15 个 crate 直接依赖 `rusqlite`（扣除取证解析 `artifacts-browser` / `artifacts-windows` 后仍有 13 个业务/服务/壳层 crate 直接耦合 SQLite），`rusqlite::Connection` / `&Connection`、source 控制库连接与 `Transaction::new_unchecked` 大量穿透调用栈。
  2. **[P0] Crate 门面（Facade）缺失**：`persistence-sqlite`、`persistence-source`、`source-kernel`、`app-services`（31 顶层 `pub mod`）、`evidence-access`（16 顶层 `pub mod`）、`import-core`（12 顶层 `pub mod`）暴露深层内部模块树，导致跨 crate 深路径强耦合。
  3. **[P0] 数据流链路协议双轨与分叉**：Proto 存在 2 个裸 `file_id` 请求、6 个双轨 `file_id + EvidenceRef` 响应以及只传裸 `file_id` 的 `FileExtractionResult`；`mcp-adapter` 部分读工具仍传裸 `file_id` 且直连 `rusqlite` 与 `persistence_sqlite::repositories::*`。
  4. **[P1] 中层依赖链过深与跨层绕过**：最长内部依赖链达 13 层（`forensics-desktop -> mcp-adapter -> app-services -> structure-runtime -> source-reconstruction -> import-core -> analysis-core -> evidence-access -> ceph-reconstruction -> source-kernel -> fs-lvm -> evidence-core -> domain`）；`forensics-desktop` 直接依赖 22 个内部 crate 绕过 `app-services`；5 个上层 crate 绕过 `evidence-access` 直连具体 `fs-*` / `image-*`。
  5. **[P2] 微文件碎片化**：部分为满足 500 行上限而机械拆出的 `< 50` 行纯转发文件放大了 `pub mod` 可见性外泄，需在不突破 500 行/100 行红线前提下收拢内部可见性。

## 2. 数据流链路协议一致性专项审计明细（CodeGraph 核验版）

| 协议缺口类别 | 精确位置 / 影响范围 | 现状问题 | 修复要求 |
| :--- | :--- | :--- | :--- |
| Proto 请求裸 `file_id`（2 处） | `proto/meow/evidence/v1/catalog.proto` (`GetFileMetadataRequest`)、`proto/meow/digest/v1/list.proto` (`ListDigestResultsRequest`) | 未携带 `EvidenceRef`（缺少来源修订与目录代次绑定） | 直接替换为 `EvidenceRef` / `optional EvidenceRef`，删除裸 `file_id` 字段 |
| Proto 结果缺失 `EvidenceRef` | `proto/meow/evidence/v1/catalog.proto` (`FileExtractionResult`) | 仅返回裸 `file_id` | 将 `file_id` 替换为 `EvidenceRef file_ref` |
| Proto 响应双轨字段（6 处） | `ClassifiedFile`（`classification.proto`）、`LinuxSystemConfig`（`linux.proto`）、`InfrastructureNetworkFact`（`graph.proto`）、`SearchFileHit`（`search.proto`）、`SearchStatus`（`preview/hex/v1/hex.proto`）、`HiveDescriptor`（`registry/browser/v1/browser.proto`） | 同时平铺裸 `file_id` 与 `evidence_ref`/`file_ref` | 删除顶层冗余 `file_id`，统一以 `evidence_ref` / `file_ref` 为唯一权威定位字段；前端经 `evidenceRecordId` / `fileReferenceKey` 派生展示键 |
| MCP 链路协议与仓储绕行 | `crates/mcp-adapter/src`（`list_files.rs`、`files.rs`、`queries.rs`、`content_index.rs`、`export_destination.rs`、`task_submission.rs`） | `get_file_metadata` 与 `analyze_image_steg` 仍使用裸 `file_id`；`content_index` / `export_destination` / `task_submission` 直连 `persistence_sqlite::repositories::*` 与 `rusqlite`（注：仓内无 `ValidationLevel` 类型，实际强绑定契约为 `EvidenceRef` + `SourceBinding` / `SourceReadScope`） | Stage 1.2 将所有 MCP 文件/取证读工具统一收敛至 `EvidenceRef` + `SourceBinding`（与 Desktop 共享 `app-services` / `evidence-access` 入口）并移除 `persistence_sqlite::repositories::*` 直连；在 Stage 2.2 随会话化改造同步移除 `mcp-adapter` 的 `rusqlite` 依赖 |
| 持久层双读写入口与裸事务 | 中上层 crate 直连 `persistence_sqlite::repositories::*`、`persistence_source::control` 裸 `Connection` 及 `Transaction::new_unchecked` / `unchecked_transaction` | 上层可绕过持久层门面与代次发布控制面直接操作 SQLite 仓储或开启非受控事务 | 通过 `CaseReadSession` / `CaseWriteSession` 与 `SourceReadSession` / `SourceWriteSession` 及闭包式不透明事务句柄访问，禁止业务层引用底层仓储或持有裸连接 |
| 活跃枚举澄清与过时兜底清理 | `UnavailableReason::LegacyUnlinked`（`domain/src/evidence_lineage/availability.rs`、`persistence-sqlite/.../availability.rs:99,290`）、`login_record_kind`（`analysis-core/.../summary/linux/mapping.rs:171-184`） | 1）`LegacyUnlinked` 为生产活跃血缘可用性原因（断言版本缺失或输出尚未登记引用），不能直接删除；2）`analysis_linux.rs:178` 仅为注释，真正的无 `recordKind` 路径推断兜底位于 `mapping.rs:175-183`（而 `linux/login.rs` 已全量写入 `recordKind`） | 1）将 `UnavailableReason::LegacyUnlinked` 原子重命名为语义准确的 `Unlinked`（`"unlinked"`），更新前后端映射与 i18n 文案；2）删除 `mapping.rs:175-183` 路径推断兜底并清理 `analysis_linux.rs` 过时注释 |

## 3. 强制编程准则（执行红线）

本次修复全流程执行以下四条不可妥协的工程准则，任何提交触发违例即驳回：

1. **不做兼容处理（No Compatibility Shims）**
   - 变更 Proto 字段、Rust 公共函数签名或会话参数时，在**同一提交/同一阶段内原子替换全部调用方**并删除旧签名、旧字段。
   - 严禁新增或保留 `*_legacy`、`*_compat`、`#[deprecated]` 桥接函数，严禁在 Proto 中同时保留新旧字段，严禁在开库或查询路径为旧 schema 做静默降级兜底（维持 fail-fast：版本不符直接返回明确错误）。
2. **不做过度防御性编程（No Defensive Bloat）**
   - 合法性校验只在**系统边界入口**（Tauri command 解码层、MCP 工具入口、外部证据文件解析器）执行一次，转化为强类型值（`EvidenceRef`、`CaseReadSession`、`CaseWriteSession`、`SourceReadSession`、`SourceWriteSession`）。
   - 内部模块间信任强类型契约，禁止跨层重复判空、重复查库校验存在性，禁止使用 `unwrap_or_default()` / `ok()` 静默吞错。
3. **不做无意义的复杂度（Zero Accidental Complexity）**
   - 封装 `rusqlite::Connection` 采用**轻量不透明 newtype**、按业务聚合的直接方法与闭包式作用域事务句柄（`with_immediate_tx`），禁止引入泛化 ORM、`Repository<T, E>` 泛型抽象塔或为单实现服务强行套 `Arc<dyn Trait>`。
   - 收口 `lib.rs` / 领域门面时禁止引入纯转发胶水模块；每一层抽象必须明确减少外部依赖或缩小可见性面。
4. **及时删去过时的链路（Delete Obsolete Chains Immediately）**
   - 同一业务数据的读/写/发布只保留**唯一权威链路**。新链路通过对应阶段测试后，必须在同一提交删除旧链路代码、旧 DTO 映射、旧辅助函数及对应过时单测，不留待清理 TODO。

## 4. 分阶段可执行修复方案（Stages & Phases）

### Stage 1：数据流协议收口与过时链路清理

**阶段目标**：消除全链路协议双轨，使 Desktop 与 MCP 共享统一的 `EvidenceRef` + `SourceBinding` 强绑定契约。

#### Phase 1.1：Proto 契约单一权威化与过时分支清理

- **更改内容**
  1. 修改 `proto/meow/evidence/v1/catalog.proto`：`GetFileMetadataRequest` 与 `FileExtractionResult` 将裸 `file_id` 替换为 `EvidenceRef file_ref`。
  2. 修改 `proto/meow/digest/v1/list.proto`：`ListDigestResultsRequest` 将 `optional string file_id` 替换为 `optional meow.evidence.v1.EvidenceRef file_ref`。
  3. 删除全部 6 个双轨响应中的冗余顶层 `file_id` 字段：`ClassifiedFile`（`classification.proto`）、`LinuxSystemConfig`（`linux.proto`）、`InfrastructureNetworkFact`（`graph.proto`）、`SearchFileHit`（`search.proto`）、`SearchStatus`（`preview/hex/v1/hex.proto`）、`HiveDescriptor`（`registry/browser/v1/browser.proto`），前端展示键与选中态统一从 `evidenceRef` / `fileRef` 经 `@/lib/evidence-reference` 派生。
  4. 将 `UnavailableReason::LegacyUnlinked` 重命名为 `UnavailableReason::Unlinked`（线缆/UI 值 `"unlinked"`），同步更新 `domain`、`persistence-sqlite`、`transport/src/lineage/names.rs`、前端 `lineage-fields.ts` 与 `i18n/structure-run/{en,zh-CN}.json`；删除 `analysis-core/.../summary/linux/mapping.rs` 中无 `recordKind` 路径推断兜底并清理 `analysis_linux.rs` 过时注释。
  5. 运行 `scripts/generate-proto.ps1` 同步再生 `crates/transport/src/proto/`、`frontend/src/gen/proto/` 与 `crates/transport/schema/`，同步切换全部 Rust 与前端调用方；新增 `scripts/check-proto-evidence-ref-guard.ps1`（含 `-SelfTest`）并接入 `scripts/run-ci-native.ps1`。
- **阶段边界**
  - **允许改动**：`proto/`、`crates/domain`、`crates/transport`、`crates/persistence-sqlite`（`UnavailableReason` 改名）、`crates/evidence-access`、`crates/analysis-core`、`crates/app-services`、`crates/mcp-adapter`、`apps/desktop/src-tauri`、对应 `frontend/`、`scripts/check-proto-evidence-ref-guard.ps1` 与 `scripts/run-ci-native.ps1`。
  - **禁止改动**：数据库 schema、SQLite/Fjall 存储引擎实现、Crate 依赖拓扑。

#### Phase 1.2：MCP 协议链路与 Desktop 对齐（不跨阶段改 `rusqlite`）

- **更改内容**
  1. 在 `crates/mcp-adapter` 与 `apps/desktop/src-tauri/src/mcp_host` 中将剩余裸 `file_id` 读工具（含 `forensics.analyze_image_steg` 等）统一升级为强绑定 `EvidenceRef`（复用 `app-services` / `evidence-access` 的 `SourceBinding` / `SourceReadScope` 校验），与 Desktop 共享同一套只读服务入口。
  2. 移除 `crates/mcp-adapter` 中对 `persistence_sqlite::repositories::{source_revision_repo, datasource_repo, job_repo, mcp_task_binding_repo}` 的直接调用，下沉到 `crates/app-services` 用例/幂等任务绑定服务。
  3. 说明：因 `McpHostQueryContext.connection: &'a Connection` 需继续传递给 `app-services` 直至 Stage 2.2 会话句柄落地，**`mcp-adapter` 移除 `rusqlite` 依赖安排在 Stage 2.2 原子完成**。Stage 2 保留对 `persistence-sqlite` 不透明会话类型的依赖；上层持久层依赖收口随后续门面与壳层治理执行。
- **阶段边界**
  - **允许改动**：`proto/meow/mcp/v1/**`（若需对齐 MCP schema）、`crates/transport`、`crates/mcp-adapter`、`crates/app-services`、`apps/desktop/src-tauri/src/mcp_host` 及受影响测试。
  - **禁止改动**：MCP 传输层框架（`rmcp`）及过早改动 `app-services` 全仓 `Connection` 签名。

### Stage 2：持久层句柄隔离与 `rusqlite` 逐层退网

**阶段目标**：清除 11 个业务/引擎/壳层 crate 的常规及开发 `rusqlite` 依赖。最终直接依赖白名单为 4 个 crate：案件存储所有者 `persistence-sqlite`、来源存储所有者 `persistence-source`，以及只读解析证据内部 SQLite 的 `artifacts-browser`、`artifacts-windows`。彻底消除跨 crate 裸 `&rusqlite::Connection`、裸 `source.db` 连接与 `Transaction::new_unchecked` 透传。

#### Phase 2.1：定义不透明会话与事务句柄（案件库 + 来源控制库）

- **更改内容**
  1. 在 `crates/persistence-sqlite` 顶层定义并导出 `CaseReadSession`（封装只读连接池借用）与 `CaseWriteSession`（封装写连接与闭包式不透明写事务 `with_immediate_tx` / `CaseWriteTx`），删除 `ReadOnlyDbConnection` 的 `Deref<Target = Connection>`，底层 `rusqlite::Connection` / `Transaction` 严格保持 `pub(crate)`。
  2. 在 `crates/persistence-source` 中定义并导出 `SourceReadSession` 与 `SourceWriteSession`（受控托管 `source.db` 连接、SQLite 事务及既有 Fjall 暂存代次的密封/发布），继续受 `scripts/check-stage6-persistence-boundary.ps1` 追踪打开边界校验。SQLite 回滚不会撤销独立的 Fjall 写入；保持既有发布协议，不引入跨存储 ACID 承诺。
- **阶段边界**
  - **允许改动**：`crates/persistence-sqlite`、`crates/persistence-source`。
  - **严禁后门**：会话与事务类型禁止提供 `as_raw_connection()`、`Deref<Target = Connection>` 或通用 `execute_sql(&str)` 方法。

#### Phase 2.2：壳层、MCP 与顶层应用服务退网

- **更改内容**
  1. 改造 `apps/desktop/src-tauri/src/` 中全部涉及 `rusqlite` 的命令支持层与作业/挂载注册模块，统一传递 `CaseReadSession` / `CaseWriteSession`。
  2. 改造 `crates/app-services` 中 `&Connection` 签名与直连 `persistence_sqlite::repositories::*` 调用。
  3. 同步改造 `crates/mcp-adapter` 使用 `CaseReadSession` / `CaseWriteSession`。
  4. 从 `apps/desktop/src-tauri/Cargo.toml`、`crates/app-services/Cargo.toml` 与 `crates/mcp-adapter/Cargo.toml` 中彻底移除 `rusqlite`。
- **阶段边界**
  - **允许改动**：`apps/desktop/src-tauri`、`crates/mcp-adapter`、`crates/app-services` 及其直接调用的持久层方法签名。
  - **禁止改动**：本阶段不调整桌面壳层对非持久层 crate 的依赖关系，不改动前端代码。

#### Phase 2.3：中层引擎逐层退网

- **更改内容**
  1. 按依赖拓扑清理剩余 8 个中层 crate 的 `&Connection`、`source.db` 裸连接与 49+ 处 `Transaction::new_unchecked` / `unchecked_transaction()`：`structure-runtime` → `source-reconstruction` → `import-core` → `analysis-core` → `evidence-access` → `ceph-reconstruction` → `emulation-services` → `source-kernel`。
  2. 从上述 8 个 crate 的 `Cargo.toml` 中彻底移除 `rusqlite`。
  3. 业务消费者退网后，允许 `persistence-sqlite` / `persistence-source` 持有各自存储驱动，`artifacts-browser` / `artifacts-windows` 仅用于只读解析取证样本内部 SQLite 数据库；合计 4 个直接依赖所有者。
- **阶段边界**
  - **允许改动**：上述 8 个中层 crate 及 `persistence-sqlite` / `persistence-source` 补充的持久化方法与会话/事务 API。
  - **禁止改动**：禁止在本阶段顺带修改文件系统解析算法、并发调度策略或 Fjall 索引格式。

### Stage 2 执行修订（2026-12-15，基于 `334b1fb0d`）

- Phase 2.1 已建立会话与事务所有者；旧 `ReadOnlyDbConnection` 及其 `Deref` 在最后一个调用方迁移的同一提交删除，不能为维持单次提交可编译而新增裸连接转换入口。
- 外部编译验证确认，私有模块内的公开父 trait 方法仍可经公开访问 trait 的泛型或 trait 对象调用。内部连接访问必须要求外部无法构造的私有能力参数；负例测试同时覆盖泛型、trait 对象、错误参数、伪造实现以及只读句柄提升为写句柄。来源只读会话和快照只返回现有 `SourceReadHandle`，不返回可写 `SourceStore`。
- Phase 2.2 的上层服务实际依赖 Phase 2.3 中尚接收裸连接的引擎；因此按完整用例迁移：持久层类型化读写入口 → 服务签名 → Desktop/MCP 调用方 → 回归测试。允许在所属调用链内先调整直接下游签名；每个用例原子替换，所有用例完成后再移除 crate 的 `rusqlite` 依赖。
- 来源 SQL 仓储、迁移脚本及连接打开实现归 `persistence-source`；案件 SQL 保留在 `persistence-sqlite`。来源会话不实现案件访问能力，两个所有者之间不传递裸句柄。源注册通过来源所有者的 `control::source_storage` 构造当前 schema 版本，再调用案件仓储的显式 `insert_with_storage`。
- 同一写会话的嵌套发布保护共用一个 COMMIT hook，按 LIFO 管理当前保护条件；每次实际提交检查全部活动条件，任一条件拒绝或 panic 后，活动作用域保留拒绝状态。进入保护前要求不存在外部活动事务，注册失败不得执行受保护操作，退出时清理遗留事务和 hook。
- 历史读取保持既有精确原生代次固定与控制库快照语义；普通目录绑定允许不可变目录摘要相同的后继代次，不引入历史 SQL 归档或 schema 变更。只读原生句柄及快照持续持有底层数据库生命周期引用。
- 首条上层迁移为调查步骤分页读取：复用既有案件只读池，在捕获的案件生命周期租约内取得 `CaseReadSession`，将游标修订读取和记录分页纳入同一只读快照；不改变写入用例、IPC 或游标格式。
- 当前进度：Stage 1 提交 `5ffe5eabb`、`3d3b80224`；会话基础提交 `334b1fb0d`；能力封装修正提交 `29cc22e57`；调查步骤读取提交 `dc849cabd`。Stage 2 全调用链迁移已完成，11 个消费者的常规及开发 `rusqlite` 依赖均已移除，驱动所有者仅保留两类持久层和两类证据 SQLite 解析器；25 份迁移 SQL 搬迁前后逐字节一致。2026-12-16 用户明确要求跳过再次全工作区验证，修复后通过必要定向检查即创建 Stage 2 本地提交，不推送、不进入 Stage 3。

#### Stage 2 验证记录（2026-12-16，已完成；按用户要求定向验收）

- **验收范围**：2026-12-16 用户明确要求跳过再次全工作区验证，修复完成后直接创建 Stage 2 本地提交。本记录区分已完成的完整运行、修复后定向验证和未执行的样本测试，不把定向通过表述为最终全工作区全绿。
- **完整运行与记录限制**：先前完整 Rust 回归执行 6797 项，6794 通过、3 失败，另有 281 项既有跳过。其能力清单过期路径/函数锚点已修正，相关 8 项复验通过；两项跨窗口归档失败已完成下述修复。后续使用 601 个重新生成的二进制启动 6803 项回归，执行中发现两项原生快照失败和一项 LVM 资源准入失败。该轮包装脚本因运行期间被编辑，在测试返回后错误执行尾部命令并覆盖主日志，退出 9009，最终计数无法核验；原失败输出、独立调试记录与各专项日志保留，不据此声称完整通过。
- **跨窗口归档**：修复共享 target result 早于实际所有者退休被删除、晚期 native processing namespace 输入见证丢失，以及显式 Namespace 元数据绑定随 capability 淘汰失效。保留精确 work key、receipt、状态、异源/过滤范围和恢复一致性断言；组合专项 21/21 通过，两个原失败测试 30/30 轮压力复验通过，共 60 次执行零失败。
- **原生快照**：原始快照在等长改写并恢复 mtime 后可能遇到 NTFS `ChangeTime` 碰撞，故并非 serde 丢失字段。修复使用新身份标记并加入经过长度/版本/FileId/名称范围校验的文件 USN，大小、时间和身份从同一个临时只读句柄采集；已有写句柄或不可用/畸形 USN 明确返回错误，不退回时间戳，不读取整个镜像。两个原测试保持全部断言，修复后 100/100 轮通过，共 200 次执行零失败；快照专项 3/3、USN 解析 4/4、原生文件及锁 5/5、内核与 scope 130/130、证据读取/摘要 21/21、注册读取/回执 34/34 通过。该身份仍为元数据变更观察，不替代内容摘要、不承诺 journal 重建连续性；保留中的 Native 句柄共享语义未调整。旧身份比较失效后需重新采集。
- **LVM 准入**：历史直接执行失败发生在第 4 个 4 MiB 区间，申请 RAW 解析预算 384 MiB、metadata 256 MiB、32 handles。活动子池申请后未超限，祖先历史聚合向量未记录。独立 CDB 重放确认分页映射在缓存查询前反复解析已验证物理输入；后续并发发布的父运行池 handles 暂缓已恢复，不能混同历史失败。真实双 PV 压力回归在修复前稳定返回 `Busy`，修复复用经过当前校验的物理快照和句柄清单，保留 reader、RAW 32-handle 水位、原缓存键及真实冷打开准入；不提高预算或吞掉错误。压力两例 20/20 轮通过，共 40 次执行零失败；证据层扩展回归 344/344 通过，7 项既有跳过。冷缓存对每个物理输入独立解析实际 backing 集合并与声明快照比较，遗漏 extent 的真实 flat-VMDK 负例修复前失败、修复后通过；最终来源身份专项 7/7 通过，保留 80 MiB 固定摘要。父池拒绝诊断补充活动状态、当前/申请后聚合向量和有效限额，准入规则不变。
- **最终定向门禁**：资源层级 14/14 通过；最新代码的原 LVM DeepVerify 用例已通过（62.355 秒），`evidence-access`、`source-kernel`、`structure-runtime` 全部 target 的严格 Clippy（`-D warnings`）通过。模块/函数/测试布局、SQLite 封装、文档与格式检查通过，基线和例外未新增。Phase 2.2/2.3 按上述验证范围完成并创建本地提交，依用户要求不再启动全工作区重跑。
- **其他已通过检查**：会话与原生只读编译契约 29 项；案件/来源事务保护 13/7 项；内核租约与提交保护 14 项；分析库 330 项；artifact 查询 16 项；时间线只读标记 4 项；时间线、嵌套证据与 Btrfs 大目录 25 项；桌面笔记协议及 SQL 中断 4 项。单 CPU 会话池复用、Linux 本地文件 ID 绑定、COMMIT 错误优先级、待发布项 Busy 暂缓和时间线原生只读路径均保留原断言。15 项架构/文档守卫、依赖政策和格式检查已通过，25 份迁移 SQL 逐字节一致。
- **前端与协议**：未修改前端和协议；前端 typecheck、lint、format:check、生产构建通过，测试 1160 通过、30 既有跳过。
- **验证限制**：私有 E01/PVE 样本变量未配置，相应 opt-in 测试未运行。额外全工作区 doctest 为 8 通过、1 忽略，3 项未修改的 EVTX 上游示例因缺少 `crates/evtx-patched/samples/security.evtx` 失败；未新增跳过或修改示例隐藏限制。

### Stage 3：Crate 门面（Facade）收口与可见性治理

**阶段目标**：在不违反 `lib.rs <= 200` 行与单文件 `<= 500` 行守卫的前提下，收口高扇入 crate 的公共 API 表面，清零深度 `>= 3` 的跨 crate 路径导入。

#### Phase 3.1：高扇入持久层与内核层浅门面化

- **更改内容**
  1. 对 `persistence-sqlite`、`persistence-source`、`source-kernel` 执行可见性降级：将全部内部实现模块改为 `mod` 或 `pub(crate) mod`。
  2. 在各自引入深度 `<= 2` 的语义领域门面模块（如独立 `*.rs` 门面文件 `<= 500` 行，内含受控 `pub use`）并从各自 `lib.rs`（保持 `<= 200` 行）导出，严格禁止跨 crate 触达第 3 层路径。
  3. 一次性更新全仓上游 `use` 语句，删除暴露内部表结构或内部工具的过渡导出。
- **阶段边界**
  - **允许改动**：模块可见性声明、`lib.rs` 与领域门面文件导出列表及上游导入路径。
  - **禁止改动**：业务逻辑实现与公共结构体语义字段；不得新增任何 `rust-module-size-baseline.csv` 或例外项。

#### Phase 3.2：业务服务与证据访问层 Facade 化与微文件收敛

- **更改内容**
  1. 收口 `app-services`（31 顶层 `pub mod`）、`evidence-access`（16 顶层 `pub mod`）、`import-core`（12 顶层 `pub mod`）、`structure-runtime` 的公开表面，按业务能力提供深度 `<= 2` 入口并隐藏内部 helper 子模块。
  2. 清理同一模块内因机械拆分产生的纯转发微文件（`< 50` 行且无独立内聚职责），在严格遵守单文件 `<= 500` 行、单函数 `<= 100` 行的前提下合并回父模块，将内部辅助函数统一收紧为 `pub(super)` / `pub(crate)`。
- **阶段边界**
  - **允许改动**：`app-services`、`evidence-access`、`import-core`、`structure-runtime` 及受影响调用方导入。
  - **禁止改动**：不得新增任何 `rust-module-size-baseline.csv`、`rust-module-size-exceptions.csv` 或 `rust-function-size-baseline.csv` 豁免项。

### Stage 4：中层依赖压平、壳层收束与守卫固化

**阶段目标**：消除桌面壳层与上层服务的越层依赖，彻底清零上层直连 `fs-*`/`image-*`，将最长内部依赖链从 13 层压平至 `<= 9–10 层`（并锁死底层驱动白名单与 CI 守卫）。

#### Phase 4.1：桌面壳层依赖收束

- **更改内容**
  1. 将 `apps/desktop/src-tauri` 中绕过 `app-services` 直接编排 `analysis-core`、`source-kernel`、`structure-runtime`、`source-reconstruction`、`import-core`、`persistence-sqlite`、`containers-bolt`、`volume-bitlocker` 等的逻辑统一下沉至 `app-services` 用例入口。
  2. 将 `forensics-desktop` 的直接内部 crate 依赖从 **22 个**收束至 **<= 10 个**（白名单：`app-services`、`transport`、`domain`、`mcp-adapter`、`portable-updater`、`infrastructure`，以及需由桌面进程直接持有 OS 句柄的 `evidence-mount`、`physical-mount`、`evidence-emulation`、`emulation-services`）。
- **阶段边界**
  - **允许改动**：`apps/desktop/src-tauri` 与 `crates/app-services`。
  - **禁止改动**：不改动前端 IPC 命令名与 Proto 线缆格式。

#### Phase 4.2：文件系统与镜像驱动边界收口及中层解耦

- **更改内容**
  1. 明确底层/驱动聚合层允许直接依赖 `fs-*` / `image-*` 的白名单：`evidence-access`、`evidence-block`、`source-kernel`、`ceph-reconstruction`（禁止反向引入环形依赖）。
  2. 清零 5 个上层/同层服务 crate 绕过 `evidence-access` 直连底层解析 crate 的路径：
     - `app-services` 移除 `fs-ntfs`
     - `import-core` 移除 `fs-ntfs`、`image-android`、`image-e01`
     - `structure-runtime` 移除 `fs-btrfs`、`fs-lvm`、`image-android`
     - `source-reconstruction` 移除 `fs-ext4`、`fs-lvm`、`fs-ntfs`、`fs-xfs`
     - `emulation-services` 移除 `fs-ext4`、`fs-fat`、`fs-lvm`、`fs-ntfs`、`fs-xfs`
  3. 将上述路径所需的通用探测、读取与日志评估能力收口到 `evidence-access` 的受控能力接口。
  4. 解除中层耦合：将 `import-core/src/native_processing_service`（15 处直调 `analysis-core` 执行分析的后处理编排）迁出至上层编排层（`structure-runtime` 或独立薄编排入口），同时移除 `source-reconstruction/src/cluster_service.rs:35` 对 `analysis-core` 的 1 处重导出，使工作区最长内部依赖链从 **13 层**压平至 **`<= 10 层`**（若同步断除 `source-reconstruction -> import-core` 可达 **`9 层`**；下段 `evidence-access -> ceph-reconstruction -> source-kernel -> fs-lvm -> evidence-core -> domain` 本身 6 层，不合并下层 crate 时不可能压至 `<= 8 层`）。
- **阶段边界**
  - **允许改动**：`evidence-access`、上述 5 个上层 crate、`domain`、`structure-runtime` 与 `app-services` 编排入口。
  - **禁止改动**：各 `fs-*` 与 `image-*` 内部二进制解析逻辑保持纯只读解析职责不变。

#### Phase 4.3：CI 架构守卫固化

- **更改内容**：沿用仓库 `scripts/check-*.ps1` 规范编写/强化以下 4 个守卫脚本（均自带 `-SelfTest` 负例自测），并接入 `scripts/run-ci-native.ps1`：
  1. `scripts/check-sqlite-encapsulation-guard.ps1`：校验全仓仅白名单 crate（`persistence-sqlite`、`persistence-source`、`artifacts-browser`、`artifacts-windows`）可依赖 `rusqlite`；禁止持久层外任何生产代码出现 `rusqlite::Connection` / `Transaction::new_unchecked`。
  2. `scripts/check-crate-facade-guard.ps1`：禁止除 `domain` / `transport` 外出现深度 `>= 3` 的跨 crate 路径导入，锁死核心 crate 顶层 `pub mod` 数量上限。
  3. `scripts/check-proto-evidence-ref-guard.ps1`（已在 Stage 1.1 引入）：禁止 `proto/` 中任何 `*Request` 含裸 `file_id` 而不含 `EvidenceRef`，禁止同一 message 同时出现 `file_id` 与 `evidence_ref` / `file_ref`。
  4. `scripts/check-layer-fanout-guard.ps1`：锁死 `forensics-desktop` 允许依赖的内部 crate 白名单（`<= 10` 个），禁止非白名单上层 crate 直接依赖 `fs-*` / `image-*`，并校验工作区最长内部依赖链 `<= 10 层`。
- **阶段边界**
  - **允许改动**：`scripts/check-*.ps1`、`scripts/run-ci-native.ps1`、`docs/documentation-index.md`。
  - **禁止改动**：不得通过豁免文件绕过新守卫。

## 5. 量化验收标准（修订版）

| 审计维度 | 当前基线 | 最终验收红线 | 自动化验证守卫 |
| :--- | :---: | :---: | :--- |
| 依赖 `rusqlite` 的业务/引擎/壳层消费者数 | 11 个 | **0 个消费者；4 个白名单所有者**（两类持久层 + 两类证据 SQLite 解析器） | `check-sqlite-encapsulation-guard.ps1` |
| 持久层外裸 `Connection` / `unchecked_transaction` | 全仓穿透 | **0 处** | `check-sqlite-encapsulation-guard.ps1` |
| 跨 crate 深路径导入（深度 >= 3） | 460+ 处 | **0 处**（`domain`/`transport` 外） | `check-crate-facade-guard.ps1` |
| Proto 裸 `file_id` 请求 / 双轨响应 | 2 / 6 处 | **0 / 0 处** | `check-proto-evidence-ref-guard.ps1` |
| `mcp-adapter` 读路径 `EvidenceRef` 强绑定 | 局部未绑定 | **100% 收敛至 `EvidenceRef` + `SourceBinding`** | MCP 集成测试 + `check-sqlite-encapsulation-guard.ps1` |
| `forensics-desktop` 直接内部 crate 扇出 | 22 个 | **<= 10 个**（白名单内） | `check-layer-fanout-guard.ps1` |
| 5 个上层 crate 直连 `fs-*` / `image-*` | 5 个上层 crate | **0 个**（仅白名单底层与聚合层） | `check-layer-fanout-guard.ps1` |
| 工作区最长内部 crate 依赖链深度 | 13 层 | **<= 10 层**（断除 `import-core -> analysis-core` 等） | `check-layer-fanout-guard.ps1` |
| 尺寸与死代码基线回归 | 1 文件豁免 / 4 函数 / 0 dead_code | **零新增豁免与基线** | `check-module-size` / `check-rust-function-size` / `check-dead-code-allow-guard` |

## 6. 全链路测试矩阵

| 阶段 | 静态与架构守卫 | Rust 并行单测 / 集成测试（Nextest） | 前端与契约校验 | 端到端 / 回归验证 |
| :--- | :--- | :--- | :--- | :--- |
| **Stage 1** | `check-proto-generated.ps1`、`check-dto-drift.ps1`、`check-proto-evidence-ref-guard.ps1` | `cargo nextest run -p domain -p transport -p mcp-adapter -p forensics-desktop` 及受影响 `evidence-access` / `analysis-core` / `app-services` | `pnpm typecheck`、`pnpm lint`、`pnpm format:check`、`pnpm test`、`check-frontend-architecture.ps1` | 构造过期 `catalog_generation` 与错配 `source_revision`，验证 Desktop 与 MCP 的 `get_file_metadata` / `list_evidence_digests` 均一致返回错误 |
| **Stage 2** | `check-command-sql-boundary.ps1`、`check-query-command-boundary.ps1`、`check-stage6-persistence-boundary.ps1`、`check-sqlite-encapsulation-guard.ps1` | `cargo nextest run -p persistence-sqlite -p persistence-source -p app-services -p mcp-adapter -p evidence-access -p structure-runtime -p source-reconstruction -p import-core -p analysis-core` | 验证只读查询与写入任务并发执行无锁争用回归 | 运行 `scripts/run-progress-real-samples.ps1` 验证导入、Fjall/SQLite 代次发布与恢复全链路 |
| **Stage 3** | `check-crate-facade-guard.ps1`、`check-module-size.ps1`、`check-rust-function-size.ps1`、`check-dead-code-allow-guard.ps1` | `cargo nextest run --workspace` | `check-doc-drift.ps1`、`check-doc-archive.ps1` | 全量 release check 与插件构建（`scripts/build-plugins.ps1`） |
| **Stage 4** | `check-layer-fanout-guard.ps1`、`check-stage4-service-boundary.ps1`、`check-stage5-parser-boundary.ps1`、`check-workspace-dep-hygiene.ps1` + 全量守卫 `-SelfTest` | `cargo nextest run --workspace` 与完整 `scripts/run-ci-native.ps1` | `pnpm build` + 全量前端测试与 `check-frontend-ui-boundary.ps1` | 运行 `scripts/check-benchmark-regression.ps1` 与 `scripts/run-webview2-media-smoke.ps1` |

## 7. 执行顺序与风险控制

1. **严格串行阶段、阶段内原子提交**：按 `Stage 1 → Stage 2 → Stage 3 → Stage 4` 推进；每个 Phase/Stage 在门禁全绿后即时提交，不遗留半迁移双轨。
2. **先立守卫红线，再锁边界**：Stage 1.1 即刻落地 `check-proto-evidence-ref-guard.ps1` 并接入 `run-ci-native.ps1`；后续各阶段同步引入对应守卫逐步收紧。
3. **禁止“顺手改造”**：每一阶段严格守住文档标注的“允许改动 / 禁止改动”边界。
