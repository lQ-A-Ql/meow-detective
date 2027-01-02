# Meow Detective 模块封装、架构健康度与数据流协议修复方案（CodeGraph 修订版）

> [!NOTE]
> 历史审计归档快照：保留审计当日路径与状态记录，最新路径以现行文档与代码树为准。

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

#### Phase 3.1 验证记录（2026-12-16）

- 持久层与内核门面迁移完成：`persistence-sqlite` 顶层 `pub mod` 声明 8 → 3（另保留浅层 `runner` 模块导出），`persistence-source` 12 → 9（另有浅层 instrumentation 导出），`source-kernel` 15 → 6。实现模块及 fixture 子模块不再公开；同名不同语义的 fixture 使用明确导出名，两个完全相同的辅助实现已去重。
- 全仓调用方原子迁移；`cargo check --workspace --all-targets -j 2` 与严格 `cargo clippy --workspace --all-targets -j 2 -- -D warnings` 通过。三个所有者 Nextest 共执行 1053 项、全部通过，6 项既有跳过，包含两类 session 编译正/负例。此处不声称全工作区测试已经执行。
- 模块/函数/测试布局、SQLite 封装、Stage 2/4/6 边界、导入优化、文档守卫及 diff 检查通过；尺寸与测试基线未增加。新 facade 守卫合成自测 74 例及无效 UTF-8 负例通过，真实扫描对 Phase 3.1 三个目标的违规数为零；Phase 3.2 的其余表面和路径仍有待迁移，不能把当前全仓 facade 扫描表述为通过。
- 不透明会话与 COMMIT/USN/LVM 行为保持原样；下节新增问题安排独立行为修复，不混入本门面提交。外部 parser 插件 workspace 在历史提交 `3b07b429e` 已删除；当前只验收 ABI、宿主及发布构建，不把宿主 fixture 结果当作外部解析器验收。

#### Phase 3.2 门面 checkpoint（2026-12-16，按用户新优先级收口）

- 六组浅门面与全仓调用方已原子迁移，app-services / evidence-access / import-core / structure-runtime 顶层公开模块数分别为 9 / 8 / 4 / 4；app-services 根源码事实数为 28。保留 P1 无产物控制结算、D Run 清单隔离和 F 原目录 scope 绑定实现；458 个 capability 物理路径/锚点、生成协议和尺寸/测试基线保持。
- `cargo clippy --workspace --all-targets --keep-going -j 2 -- -D warnings`、55 包格式检查、全仓 facade 正常扫描、95 项 facade 自测及 UTF-8 拒绝通过；模块/函数/测试布局及其自测、SQLite/服务、Stage 0/2/5/6、SQL、parser、媒体/发布、依赖及文档边界通过。首轮自动迁移出现裸 png/gif token 改写、自门面上游依赖替换和本 crate 路由错误，均在最终编译前/编译诊断中修正；旧错误候选已精确撤销，新候选逐文件解析和作用域复核，没有将初稿当作最终成功证据。
- 完整 Nextest 首轮 fail-fast 执行 2999/6844：2998 通过、1 个截断夹具失败、281 项既有跳过，余 3845 未执行。原因为测试保留 WRITE 句柄，Windows 原生身份观察先得到共享冲突 32；独立测试提交 `7dbac4bf3` 关闭 writer 后再读，保留 InvalidData 和输出未动断言；结构访问 6 项与 snapshot/native/锁 8 项定向通过，不改生产共享策略。
- 对原已通过身份集合取差续跑 3846 项，按 2026-12-16 21:18 用户“先完成新增八项实现，后续全量先判必要性”的新指令在运行中停止。停止时实际完成 3167：3165 通过、2 个 Android sparse 夹具共享冲突 32 失败；原轮及续轮唯一通过身份并集 6163/6844，另 681 尚无最终通过结果（含两失败及未完成项）。这不是最终全工作区全绿；不新启动 release 或完整冷构建阻塞追加实现。first-run 未捕获全 Rust 起点 hash，沿用已通过结果依据运行期间源码冻结记录与唯一测试夹具提交；当前源码 hash 和精确测试身份清单用于后续比验，不补造历史证明。
- 本 checkpoint 先显式纳入所有新门面与 guard、核 stage/tree 内容及 protected 零意外差异，再创建独立本地门面提交；已知 Android 测试句柄生命周期修正另笔测试提交并定向验收。按新优先级不要求再次全仓冷编译/全量测试，干净树仅按实际新增模块/门禁选择最窄的完整性检查，记录未执行限制，不预写成功。不推送、不进入 Stage 4；随后转专项 I（合修 1/2）→J→K 及 L/M/N/O 的实际实现。

#### Stage 3 后续专项规划（2026-12-16 用户补充，待执行）

下列专项已纳入待办。Phase 3.1 门面提交验证完成后，先实施专项 C（无产物终态）、D（Run 清单隔离）及 F（摘要版本绑定），各自独立回归与提交，再继续 Phase 3.2 门面迁移。其余专项保持待办，按后续优先级衔接。用户在 2026-12-16 进一步明确了“先修导入，再修摘要”的顺序；当前纯可见性迁移不混入业务修复，不提前执行 Stage 4。 专项 C、D、F 现已分别完成独立提交（`2568a4d7a`、`56f7ff124`、`588dcbf13`）；20:08 新增第 1–8 项按下节专项 I–O 独立规划，先收口 Phase 3.2，再依 I（合修 1/2）→J（取消）→K（受理/重复键）推进。

**专项 A：区分宿主 USN 缺失与证据变更（2026-12-18，后端）**

- **行为**：宿主 NTFS/ReFS 返回经过验证的零 USN，或明确报告日志未启用、正在删除、查询不支持时，继续采集与读取，使用已有的卷/文件 ID、大小和时间戳。每次建立物理读取作用域时，若任一成员缺少 USN，合计记录一次不含路径或文件名的后端告警；身份重验和摘要的元数据采样保持静默。元数据不变不等于内容已校验。不增设哈希流程、IPC、前端告警字段，不改原始证据或宿主日志。
- **边界**：缺失的 USN 不匹配已记录的非零 USN；已绑定来源不能因此复用旧结果。权限、共享冲突、普通 I/O、畸形记录、未知版本及 FileId 不匹配仍原样拦截。FAT/exFAT 的读窗口策略不变；CI 仍验证有效 USN 来覆盖强校验路径。
- **验收**：使用隔离测试模拟零值而不更改宿主日志，覆盖首次采集、重复读取、已记录 USN 随后丢失/变化。解析用例单独检查无日志状态、权限、记录完整性与 FileId，保留真实 NTFS 等长改写并恢复 mtime 的回归。[微软变更日志说明](https://learn.microsoft.com/en-us/windows/win32/fileio/creating-modifying-and-deleting-a-change-journal)。

**专项 B：共享提交保护栈，保持两类会话所有权**

- **已核验重复**：案件库与来源库的 `session/fence.rs` 各 127 行；除 `DbError` / `DbResult` 导入及两条 case/source 错误文案外，保护栈实现相同。共享目标限于 LIFO 保护栈机制，不引入通用仓库或统一会话。
- **实现归属**：复用 `persistence-source` 已有的 `persistence-sqlite` 依赖，将纯内存保护栈保留为一个实现；通过命名的不透明栈/令牌及类型化机制错误提供必要共享入口，并在原所有者内部将错误转换为案件或来源语义。不新增驱动所有者、不新建通用存储 crate，不通过 `pub mod session` 或裸连接导出实现复用。
- **保留边界**：`CaseWriteSession`、`CaseWriteTx` 与 `SourceWriteSession`、`SourceWriteTx` 保持独立；各会话仍自行安装/卸载 COMMIT hook、控制 SQLite 事务和失败清理。共享实现不获得连接或会话访问能力；不增加跨库 ACID 承诺。完成替换后在同一提交删除重复栈实现。
- **必须保持的语义**：单会话嵌套共用一个 hook；每次提交检查全部活动条件；拒绝与 predicate panic 在活动作用域内粘滞；令牌只属于本栈并按 LIFO 弹出；错误栈/锁中毒拒绝提交；predicate 的析构在解锁后执行；已有事务拒绝进入；注册失败不执行业务；panic、捕获对象析构 panic、遗留事务和 hook 清理的原语义不变。
- **验收**：共享栈直接验证令牌所有权、嵌套顺序、全部条件、拒绝粘滞、predicate panic/析构与锁中毒；两类所有者分别执行现有 COMMIT fence 与 lease 回归，覆盖注册失败、事务回滚、错误优先级和 panic 清理。会话编译负例、SQLite 封装守卫、crate facade 守卫及尺寸守卫全部保留；不因共享而开放 `raw_conn` / 通用 SQL / 来源只读写提升能力。

**专项 C（P1）：没有成功证据产物时仍能写入失败或取消终态**

- **已核验链路与范围**：[report.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_runtime/report.rs) 仅从 `Succeeded`、可用且有 proof 的活动收集 `publication_guards`；[completion.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_run_service/completion.rs) 的 `commit_report` 无条件调用 `SourcePublicationFence::with_case_guards`；[fence.rs](file:///d:/process/forensic/crates/source-kernel/src/source_runtime/lease/fence.rs) 保持拒绝空 guards。因此 Run 已进入 Running、至少一份输入已登记而全部活动失败或首份有效证明前取消时，正常终态事务可能根本未执行，`finish_outcome` 随后尝试 Running → Interrupted。此前已提交的活动/bootstrap 失败仍存在，缺少的是最终 target/goal 失败记录与正常终态；Job 可能按 Interrupted 映射为 failed，不能笼统写成全部失败信息丢失。区别于启动前 Queued → Cancelled 与 `captures.is_empty()` 的 `finish_bootstrap`：这两条已有无凭证终态路径，不能拿它们代替本缺陷回归。
- **复用现有正确模式**：[window_archive.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_runtime/window_archive.rs) 已将没有成功产物时的控制结果归档与证据发布保护分开。最终收尾应按该模式实现：没有产物仍可写任务结果，真正发布证据时才要求有效凭证；保留事务、owner/attempt 与取消选择的一致性。
- **修复约束**：区分“写失败/取消及失败原因的控制记录”和“发布已验证证据”。仅控制记录的收尾允许在案件所有权、attempt、当前控制选择与取消约束下提交；成功/部分成功目标、evidence IDs、分析/原生产物、血缘或发布声明仍必须走非空、有效且同案的证据 guards。不得把 `validate_guards([])` 改成成功，也不得仅以 `guards.is_empty()` 决定任意报告都能绕过证据发布。无凭证报告一旦含任何成功证据声明应明确拒绝。
- **验收**：两项端到端回归分别让 Run 实际进入 Running 后所有活动失败，以及首份有效 proof 前触发取消；断言 Run 正常终态、Job 对应失败/取消状态、原始原因及目标/goal 失败记录完整，不被收尾错误覆盖为 Interrupted；不得新建证据发布记录。加入“无凭证却携带成功目标/产物”的拒绝负例，并保留已有空 guard、异案、撤销、失效证据的发布拒绝测试。

- **验证完成（2026-12-16，独立修复提交）**：修复前资源限制、I/O 失败、Running 后首份证明前取消分别独立复现 `publication requires input guards`；共同进程的后续夹具锁中毒未作为独立复现证据。修复把无可用证据时的控制记账放入同一案件事务，并先验证无正向证据声明；非空 guards 继续使用原发布 fence，`validate_guards([])` 保持拒绝。三项完整 Run/Job 生命周期回归与十二项收尾/撤销/退休窗口/回滚专项通过；`structure-runtime` 全 target 严格 Clippy、格式、模块/函数/测试布局、SQLite/来源持久层及 Stage 2/4 边界、文档守卫通过，独立复核无新增问题。尺寸及测试基线未新增，本条不代表全工作区回归已执行。

**专项 D（P2，既有问题）：证据集清单恢复按 Run 隔离**

- **已核验链路**：[job_submission.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_import_service/job_submission.rs) 先提交 Job、Run、请求绑定，再调用全案 `recover_pending_manifests`；[recovery.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_import_service/recovery.rs) 在清单校验、文件内容比较或写入失败时立即返回。因而不相关 Run 的待恢复文件可让当前导入在已经登记后返回错误。按既有缺陷治理，不归因于本次门面收口。
- **修复方向**：提供以 `(case_id, run_id)` 为单位的清单补写入口，当前提交、应用层重放、worker 启动、retry/resume 均只处理自身 Run（仅修提交入口不足以隔离完成链路）；全案恢复逐 Run 隔离处理并返回明确的成功/失败汇总，不因一个失败丢掉后续 Run 的恢复机会。失败原因和待恢复状态保留在原 Run 或其已有持久化 handoff 上；不得只写日志或吞错后返回“全部成功”。当前 Run 的业务是否允许调度仍由自身清单状态决定。
- **证据与路径边界**：保留 payload 摘要、UUID、案件控制路径和现有文件逐字节比较；补写使用原持久化 import-set ID 与 payload，不因重放重新规划集合；普通单镜像无 handoff 合法，需要清单的 Run 缺 handoff 必须拒绝。不存在的目标采用原子 no-replace 发布，处理并发创建冲突，不依赖“先 exists 再 rename”保证不覆盖。不覆盖不匹配文件，不跨 Run 借用清单，不重复创建 Job/Run/request 绑定。复用已有 handoff/生命周期存储及 `mark_manifest_failed`（现表已有 `failed/error_message`），不为这一隔离修复新增平行恢复表；仅在确需新增诊断信息时使用所有者类型化方法及显式迁移，不在业务层写 SQL。
- **验收**：让同案 Run A 的多镜像清单持续失败（内容冲突和写入故障各有覆盖），随后 Run B 的单镜像导入应正常提交、执行和结束；断言 B 的 Job/Run/request 关系正确、A 的原文件未变且失败仍可见；覆盖 B 的重放、worker、retry 路径以及全案恢复跨页混合成功/失败，重启/重复恢复不会新增绑定、丢失失败或阻塞 B。
- **验证完成（2026-12-16，独立修复提交）**：当前提交、应用层重放、worker 与 retry/resume 改为仅恢复持久化当前 Run；批量恢复记录类型化逐 Run 结果和原 handoff 的脱敏失败，继续后续 Run，真实数据库失败仍传播。新清单以唯一暂存文件、`sync_all` 和 `persist_noclobber` 原子发布，冲突字节不覆盖；`written` handoff 及已有合法后置 hash 更新路径保留。修复前两项独立用例分别证明失败未持久化和不相关 worker 被全案恢复阻塞；修复后十项隔离回归通过，另有 131 条 handoff 的跨页回归通过（第一页 128 条均失败，第二页仍恢复两条合法清单；首扫 129 失败/2 恢复，次扫 129 失败/0 恢复）。既有崩溃重放回归通过（1 项子进程 helper 保持忽略），writer/hash 两项通过；四个受影响 crate 全 target 严格 Clippy 及追加跨页后的 app-services 严格 Clippy、格式、模块/函数/测试布局、SQLite/服务边界和 diff 检查通过。独立复核无新增问题，尺寸与测试基线未改；此处不声称已执行全工作区回归。

**专项 E（P3，仅确认重复调用）：LVM 热缓存共用本次物理验证观察**

- **已核验条件**：全 `PhysicalManifest` 且未提供 `VerifiedInputs` 时，[composite_resources.rs](file:///d:/process/forensic/crates/evidence-access/src/source_runtime/composite_resources.rs) 的句柄预算调用 `validated_physical_snapshot`；[mapping_cache.rs](file:///d:/process/forensic/crates/evidence-access/src/lvm/mapping_cache.rs) 的 `input_snapshot` 再验证每份输入，随后 `snapshot.validate` 验证合并集合，命中缓存后 `mapping.validate` 又验证缓存快照。成功的 warm `prepare` 共调用 `2N + 2` 次 `SourceSnapshot::validate`（N 为输入 tuple 数）；物理观察次数为 `2S + 2U`（S 为逐输入成员数之和，U 为合并去重路径数）。普通独立物理成员经历四轮观察，但不等于全流程只验证四次。冷 miss 还独立核对实际 backing，实际 reopen/open-volume 另有安全边界检查；它们不算作可直接删去的重复。未测耗时，不能据此承诺性能收益。
- **修复方向**：在单次 prepare 中形成不可变、绑定本次输入身份的已验证观察，句柄计数、合并快照和缓存键共用它；保留 RAW parser 峰值 handles 计算，不能仅因为提供已知句柄数而清掉 `needs_raw_parse`；命中时核对缓存项与本次观察的精确身份。观察不作为跨请求的长期可信缓存，不因热命中跳过后续 reader-open、读取范围或发布检查；缓存初始化/并发等待结束后仍需重新校验，不能复用等待前已经过期的观察。保留冷 miss 对每份 RAW/E01 实际 backing 成员集合与声明快照的独立核对；不提高资源预算，不吞 `Busy` 或身份错误。
- **验收**：按调用计数分别验证热 hit、冷 miss、已有 `VerifiedInputs` 和混合映射输入；断言本次准备阶段只执行计划内的一轮物理观察。输入变更、同 ID 改写、缺失成员、冷 flat-VMDK 漏声明 extent 均必须拒绝，真实 reader 打开与 publication fence 继续校验；前述双 PV 资源压力回归保持通过。计时基准单独记录并明确是否实际测量。

**专项 F（P2）：文件摘要查询保持原始 scope 到返回**

- **已核验链路**：[results.rs](file:///d:/process/forensic/crates/evidence-access/src/digest_service/results.rs) 校验 `file_ref` 后仅保留无代次的全局文件 ID，并据此读摘要；[identity.rs](file:///d:/process/forensic/crates/evidence-access/src/digest_service/identity.rs) 的 `snapshot` / `snapshot_files` 重新读取当前来源、目录和 capture，未持有入口 scope。两段之间发布新代际时，请求可能使用新代指纹计算 stale，而不是拒绝旧引用。
- **修复方向**：保留入口解析的原始 `SourceReadScope`，将它传入文件身份/指纹计算，以 `scope.open_control_reader()` 固定已捕获的目录 reader，并以该 scope 验证 capture 和文件元数据；在任何结果（包括空列表）返回前再次验证同一 scope。不要以重新捕获“当前 scope”替代原 scope，不把裸 ID 当版本权威。保留既有同摘要不可变目录后继代次的合法语义；不同内容/代次错配必须失败。
- **验收**：构造两代共用同一文件 ID、内容及目录摘要不同，在首次校验后确定性切换来源代次；旧请求既不能返回新代摘要，也不能按新代指纹产生 stale 结论。覆盖切换后摘要列表为空、返回前切换、来源删除/撤销及同摘要允许后继；无文件过滤的来源级查询保持其显式契约，仍可在没有 ready catalog 的场景返回来源 stale 信息，不因本修复强加文件级 scope。文件过滤也会包含 repo 合法返回的来源级记录，它们保留来源指纹语义，但整个请求仍执行原文件 scope 的返回前校验。
- **验证完成（2026-12-16，独立修复提交）**：在生产摘要代码不变的状态下，两项旧 API 确定性回归分别复现旧 G1 引用成功返回 G2 摘要且 `stale=false`、保留 G1 摘要却按 G2 判断 `stale=true`；两项均在预期拒绝断言处失败，未将编译错误作为复现证据。修复将入口 scope 留到指纹和最终返回，固定原 generation reader 与原 revision/acquisition；空列表和来源级记录也校验整个文件请求，同不可变摘要后继仍允许。十项新增结果查询回归与十三项既有 digest/captured 回归共 23 项通过，实际导入、读取并计算文件摘要的 `file_digest_publication` 回归通过；`evidence-access` / `persistence-sqlite` 全 target 严格 Clippy、格式、模块/函数/测试布局、SQLite、Stage 4/6、媒体及文档守卫通过，独立复核无阻塞问题。未修改基线，不代表全工作区回归已执行。范围限于 catalog/revision/lease 一致性：逻辑目录子文件在 metadata 采样后再变化的持续物理身份策略未扩展，不能将本次目录换代测试当作该边界或新增 RAW/E01 物理变更红绿证据。

**专项 G（P2，契约一致性）：MCP 公布 schema 与文件执行入口对齐**

- **已核验执行端**：[files_codec.rs](file:///d:/process/forensic/apps/desktop/src-tauri/src/mcp_host/execution/files_codec.rs) 对 `get_file_metadata`、`analyze_image_steg`、`extract_file` 明确拒绝缺少 `fileRef`，且经 `file_from_proto` 限定为文件引用；[steg.rs](file:///d:/process/forensic/crates/transport/src/preview/steg.rs) 的正常 `bound_report` 返回路径必定填充 `binding`。用户及本轮 Python `jsonschema` 验证均确认：实际生成文件与 `mcp_files::schema` 公布投影允许 `{}`、空/错误种类的引用；三个请求顶层均缺少 `required`，共用 EvidenceRef 还允许没有分支。隐写 schema 同样允许无 binding 的正常状态对象。验证使用安装的 `jsonschema 4.25.1`，未执行实际工具调用；运行时结论来自执行器源码。原始 `report` 转换器可构造无 binding 值，必填保证仅指 MCP 正常 `bound_report` 返回路径。
- **修复方向**：从现有 Proto/声明与 schema 生成链路的一处语义约束声明“必填、非 null、文件引用分支”及绑定结果必填；同一约束同时约束 MCP 公布和运行时解码边界，避免两份工具特判列表。源码落点为 Proto 字段元数据、`buf.gen.yaml` / `scripts/generate-proto.ps1` 与 descriptor 驱动的有界语义约束生成，现有 JSON Schema 生成器只支持 presence，尚不能按字段限制 EvidenceRef 分支；不得全局缩窄共用 EvidenceRef 或把全部 Protobuf 字段强制必填。更新源声明并执行仓库生成脚本，同步 Rust/TypeScript/schema 输出，不手工改生成文件。IPC 与文件定位继续以 `EvidenceRef` / `SourceBinding` 为权威。
- **验收**：读取实际 `list_tools` 导出的输入/输出 schema，用同一输入矩阵比对 schema 与边界解码器：缺失/null/空 `fileRef`、错误引用种类、缺字段、合法文件引用。结构合法但来源已失效仍可由领域运行时拒绝，此类状态验证不强塞进 JSON Schema。隐写正常结果必须满足必填 `binding`，移除它的负例应被 schema 拒绝；保留现有生成一致性与 MCP 运行测试。

**专项 H（P2，接口契约风险）：SQLite 事务与 Fjall 暂存/发布明确分工**

- **已核验接口**：[session.rs](file:///d:/process/forensic/crates/persistence-source/src/session.rs) 的 `SourceWriteTx::open_store` / `open_store_for_write` / `require_store` 可返回独立可写 `SourceStore`；`with_tx` 在闭包成功后才提交 SQLite，闭包报错仅回滚 SQLite。接口不保证 Fjall 独立提交随 SQLite 回滚。当前接口能力缺口与生产数据损坏须分别举证；现有只读/快照会话已返回 pin 的 `SourceReadHandle`，这一正确边界不得回退。
- **修复方向**：复用现有代次暂存、密封、发布与恢复机制：Fjall 权威产物写入隔离的未发布代次；SQLite 事务仅校验预期来源/代次并发布控制指针及必要发布记录。现有分析提取、carving、timeline 已有暂存路径应优先复用；Android 当前 parser-family 写和 Linux 派生 summary cache 的直接写路径须单独判定职责，不能把它们当作已证明的事务失败污染。失败清理或恢复未发布暂存，崩溃后依据控制库、密封凭据和既有恢复记录决定发布或回收；不伪造跨存储 ACID，不建立“万能事务”、泛型仓库或第二套发布状态机。
- **能力边界**：审计从事务、访问 trait、runtime 和 repository 返回可写 store 的全部可达链路；只移除事务方法而让同等写能力经 trait 原路返回不算修复。读句柄仍不能提升为写；写会话和已发布读取者的代次 pin、source/case fence、manifest/seal 核对保持原语义。消费方在同一专项原子迁移，不保留新旧写链路。
- **验收**：用故障注入覆盖暂存写后闭包失败、SQLite COMMIT 拒绝、密封后崩溃、指针提交前后重启及清理失败；断言当前发布代次与已发布内容不受失败写入影响，未发布且所有权证据完整的代次可恢复/回收；未知或未密封的崩溃残留在缺少所有权证据时保留，不承诺现有 GC 会清理全部残留；恢复不重复发布。保留只读/快照无写权限和会话编译负例，不把“SQLite 回滚成功”误当作跨库存储回滚的证明。

#### Stage 3 追加审计（2026-12-16 20:08 用户补充；按专项独立修复与验收）

本节保留对 `588dcbf13` 及 Phase 3.2 冻结工作树的源码复核，修复进展按各专项验收记录更新，不把源码审查或候选提交当作已完成运行验收。2026-12-17 对 `14a10b64b` 的用户复核发现：结果库缺版本标记仍会中断开案，第 3 项尚未向界面公开后端准备失败取消能力，另有执行/补发共用重试键冲突。因此撤回“八项全部闭环”的结论；旧定向通过只证明其实际覆盖范围，新缺口须分别修复与验收。`588dcbf13` 已修复摘要历史请求中途换用目录代际，继续列为已修；逻辑子文件持续身份另列第 5 项，不能混同。门面提交 `e58e46608` 已独立收口；行为修复按用户要求先合修第 1、2 项，随后取消（第 3 项）和重复提交（第 4 项）。其余按优先级独立实施，不混入纯可见性提交，不提前进入 Stage 4；后续不默认重跑工作区 Nextest 或 release，只补实际受影响契约与覆盖缺口。

**专项 I（P1，合修用户 1/2）：结果发布逐 Run 隔离与统一 Run/Job 恢复**

- **已复核链路**：[recovery.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_run_control_service/recovery.rs#L18-L92) 当前只隔离清单 `Manifest` 错误，结果发布仍在循环末尾 `publish(...)?`；缺失的输出/回执、schema/hash/版本不符可退出本轮批处理。[opening.rs](file:///d:/process/forensic/crates/app-services/src/case_service/opening.rs#L97-L104) 在建立活动案件前执行恢复，再将该错误包成 `InvalidCaseDir`。同案 B 即使完整，也可能因先访问 A 而未恢复；未验证结果拒绝发布仍是正确边界。
- **状态双轨**：清单失败的 Queued Run 被跳过，[桌面开案](file:///d:/process/forensic/apps/desktop/src-tauri/src/state/case_lifecycle/open.rs#L33-L43) 随后执行通用 Job 恢复。[job_service.rs](file:///d:/process/forensic/crates/app-services/src/job_service.rs#L213-L240) 只排除 awaiting-dispatch 的 MCP task binding，没有排除结构 Run 管理的 Job；[JobRepo](file:///d:/process/forensic/crates/persistence-sqlite/src/repositories/job_repo.rs#L222-L275) 将剩余 pending/running/cancelling 统一标 failed，可能形成 Run=Queued / Job=failed 且丢失具体准备原因。
- **单一所有者**：由 Run 生命周期统一决定其绑定 Job 的恢复状态与错误。清单阻塞且未启动的 Run 结算到合法可重试终态；执行已终止但投影失败的 Run 保持真实 attempt/result 历史并暴露恢复故障。校验 current owner/attempt 和 Run→Job 绑定后，同一案件事务写控制状态、类型化脱敏诊断和 Job 投影；通用恢复按真实绑定排除此类 Job，不以 job kind 字符串猜所有权。其他普通 Job、MCP awaiting-dispatch 规则保留。
- **错误边界**：缺失/损坏的本笔 output、receipt、版本/schema/hash 不符记录到对应 Run 并继续其余 Run；SQLite 损坏、案件控制库不可读写、事务提交失败，以及诊断自身无法可靠保存等案件级故障继续传播。不能一概吞掉 `DbError` 或所有 I/O。控制记账不得依赖尚未取得的证据验证，真正可用证据发布仍必须经过原 proof/receipt fence。
- **恢复与重试闭环**：[publication.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_run_control_service/publication.rs#L18-L70) 的 `collect_outcome` 可在 publication row 建立前失败；现有 `mark_publication_failed` 只更新已有 row 且无生产调用，单独调用它不足以持久化此类故障。现 `prepare_publication` 冲突不更新、`mark_published` 只接受 prepared/published，因此需补合法的失败后重新准备/清错转换。复用既有生命周期存储与所有者类型化方法，确需扩字段时显式迁移，不伪造成功 outcome/hash，不造平行恢复表或万能状态机。查询链必须把实际故障投影到 Run、Job、既有传输和 UI，而非仅写日志。
- **原 Run/Job 重试**：[retry.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_run_control_service/retry.rs#L63-L87) 当前要求旧 attempt 未发布时先 publish；缺失旧结果会再次阻断重试。可修复结果允许精确 owner/attempt/hash 核验后幂等补发；不可恢复且用户重跑时，应按既有 retry 所有权创建新 attempt，保留旧故障和不可用证据边界，复用原 Run/Job，不要求先将坏结果伪称发布成功。
- **首条验收**：A 已有成功活动但缺输出/回执，B 结果完整；退出重开后案件正常打开，B 正常发布且校验独立字节/namespace oracle，A 不发布坏结果并显示同一具体故障及可恢复状态。修好或重试 A 保留原 Run ID/Job ID；旧失败/receipt 历史保留，无新增绑定/Job。另覆盖 >256 Runs 与 >128 清单跨页局部失败、重复开案、publication 建 row 前后失败及 failed→prepared 恢复、控制记账事务回滚和案件库真实故障。保留并更新 D 原隔离回归的状态断言，不删测试/弱化计数。

- **本笔实现与定向验收（2026-12-16）**：迁移 `0099_structure_run_recovery` 把类型化 preparation/publication 故障存入原 attempt，控制状态、脱敏原因和原 Job 同事务结算；通用 Job 恢复按真实 Run 绑定跳过。案件恢复继续处理其他 Run，成功执行但发布失败可按独立 publication 请求键重试原 attempt；失败/中断重执行沿用原 Run/Job 并保留历史。`failed→prepared` 只接受同 owner/state/hash，已有摘要字节也校验实际 SHA-256。状态查询、Protobuf 与 UI 显示具体可重试原因。
- **已运行证据与限度**：旧生产代码两条实际运行红例后，最终定向应用矩阵 58 个唯一用例全部取得 PASS（包括实际 A/B 四文件字节 oracle、三类已准备摘要故障、原选择重试及取消、固定 300 秒准入超时）。仓储 15 个唯一用例、分类 3 例、Rust 协议 2 例、前端 13 例与 typecheck 通过；受影响五包严格 library Clippy、模块/函数/测试布局、SQL/SQLite/门面及文档守卫通过。不重跑已绿用例或工作区/release；额外 saved receipt `Invalid/Binding` 只在实际读取边界分类，真实数据库和其他 receipt 错误保留。坏不可变回执不通过关闭触发器或约束注入，其证据限于类型级回归与现有真实缺结果 A/B 验收。

- **2026-12-17 补验修正（P1 结果库缺失）**：`14a10b64b` 的上述 A/B 缺失验收删除的是输出 checkpoint，未触达结果库目录存在而 Fjall `version` 缺失的路径，不能据此宣称结果库故障已全部隔离。新增真实 A/B 用例先完成两个 ISO 导入、读取实际结果成功，保留全部 catalog 输出 checkpoint/receipt，仅移除 A 的 `analysis-results/publication-pages/version`；旧实现实际返回 `InvalidCaseDir`。修复仅在原 attempt 的 `read_analysis_result_with_scope` 读取边界把 typed `Runtime(MissingRoot)` 转为 `ResultMissing`，不修改来源通用 open、不按路径/文案猜错。修后案件正常打开，B 发布且四个文件字节 oracle 正确，A 诊断为 `result_missing`；恢复原 version 字节后原 Run/Job/attempt 可补发。该真实例和两条案件记账/投影故障负例 3/3 通过，普通 Runtime/Control/Source I/O/PermissionDenied/Database 类型保留负例 1/1 通过，structure-runtime/app-services 严格 library Clippy 通过；原检查点与回执前后完全相同。其余旧通过结果不作新增缺口的替代证据。

**专项 J（P1，用户 3）：未启动取消直接控制结算**

- **已复核链路**：[cancellation.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_run_control_service/cancellation.rs#L23-L62) 持久化取消并对 Queued Run 复用执行入口；[worker.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_run_control_service/worker.rs#L143-L153) 先恢复清单再检查取消，清单故障可能由外层 `interrupt_job_outcome` 记成 Interrupted。仅前移检查仍不够，现 `settle_queued` 转 Cancelled 后继续通用 publish，仍可能依赖未生成结果。
- **范围与验收**：在 current owner/attempt、Queued、未启动且无已发布内容的约束下，以控制事务直接结算 Run=Cancelled、Job=cancelled 和原取消选择，不依赖清单/结果重建、不伪造证据。保留 Running、目标级取消、draining/consumer scope 及已有有效发布结果。坏清单/目标不可写时取消应不启动 worker、不覆盖原冲突文件、不变成 Interrupted、不新增发布；重复取消和重开状态一致。排在专项 I 之后独立实施。

- **独立提交验收（已完成）**：`c22e6fb4c` 在原取消入口、worker 与案件恢复的清单处理前，先对 current owner/attempt、全 Run 取消、未启动且无结果内容的尝试做同事务 Run/Job 控制结算；不建立 outcome/publication row。旧实现两条真实失败（公开取消回准备错误、持久取消重开仍 Interrupted）与原发布保护一条通过；补丁后新三例及四条原取消回归共 7/7 通过，三包严格 library Clippy 和模块/函数/测试布局通过。原有效发布结果、Running/目标取消与 consumer scope 保留。

- **2026-12-17 用户复核后的界面闭环修正**：上述 `c22e6fb4c` / `14a10b64b` 验收覆盖后端准备失败取消，没有证明调查卡片能提供入口。新增 `RunSummary.can_cancel` 与 Protobuf 字段 9，查询在同一读快照投影并纳入 query version；准备失败可取消判断直接复用实际写事务的 `preparation_cancellation_job` 只读谓词，执行仍同事务再次核验。界面只以 `summary.canCancel` 决定 Cancel 按钮，不凭 Interrupted 或 recovery stage 推断；普通中断、旧 owner/attempt、已执行 Job、发布结果都不获得新增权限。生成输出由正式脚本更新，未修改通用状态转换、取消 scope 或数据库约束。新增后端仓储能力正/负例 2/2、真实准备失败查询→取消→能力为 false/版本变化及既有真实发布结果不可取消 2/2、Rust 协议 3/3 通过；正确生成字段的前端 status/codec 19/19、typecheck 和定向 lint/format 通过，四包严格 library Clippy 通过。普通 Interrupted、旧 attempt、已执行 Job 和已发布结果仍不因界面推断而获得取消能力；这是本次新增入口闭环证据，不以旧后端测试代替。
- **执行与发布重试键修正（独立 `61e9e2a4d`）**：上轮虽区分后端请求用途，前端同 attempt 仍按相同 selection 复用键，导致执行重试后补发冲突。旧 hook 的同 Run/attempt/scope 两条真实失败已复现；新 hook 对 execution/publication 各保一个稳定 selection/key，不互相清除，未知结果和普通重渲染仍沿用各自键。修复后新 hook 三例和原 status 六例 9/9、typecheck、定向 lint/format 通过，不放宽后端用途校验。

**专项 K（P2，用户 4）：区分请求受理与准备结果，固定一次操作的请求键**

- **已复核链路**：[job_submission.rs](file:///d:/process/forensic/crates/structure-runtime/src/structure_import_service/job_submission.rs#L62-L89) 先提交 Job/Run/request，再因自身清单恢复失败返回 Err；[应用重放](file:///d:/process/forensic/crates/app-services/src/import/submission.rs#L17-L28) 也在补写成功前不返回原身份。`ImportTask` 尚无“已受理、准备失败”分支；[前端 hook](file:///d:/process/forensic/frontend/src/features/import/hooks/use-import-data-source.ts#L12-L20) 在无键的每次 mutation 内生成 UUID，向导当前未固定一次操作键。后端同键幂等已存在，但再次点按可换键后新增 Run/Job。
- **范围与验收**：事务成功后返回原 Run/Job 身份及类型化 accepted + preparation_failed、原因和可重试性；事务前/案件级写入失败仍报正常错误。受理不等于可调度，准备失败不得启动工作；重放不重规划原集合、不换 ID。通过 Protobuf 源声明同步传输与卡片，前端一次操作在网络重试、未知结果和再次点按时沿用键；确认新导入或输入变化后换键，不能按同路径永久去重。覆盖提交后故障/响应丢失重复操作只有一套绑定/Run/Job、同键改输入冲突、新键确可新增，以及实际原因/重试入口可见。排在取消修复之后。

- **本笔实现与定向验收（已完成）**：事务已提交的 manifest 局部故障返回原 Run/Job、类型化准备故障与可重试原因，失败仍由 Run/Job 同事务记账；准备失败和非 Queued 重放均不调度。回执把原 owner 的 attempt 状态与诊断放入同一读快照，未重新选择 successor。imports 专用 Protobuf 响应保留原 RunReference 并增加 Job 与准备故障；前端向导显式操作键及 hook 失败回退键保持未知结果重试幂等，真实 case-opened/closed、输入变化或新会话重置，迟到旧响应不清新操作键。全局 settings 不在前端另建权威，同键设置变化按后端安全冲突提示要求显式新操作。
- **取消与迁移边界**：正式 `0100_preparation_failure_cancellation` 仅允许 exact current owner、Preparation 诊断、空且未启动 attempt、原失败 Job 和全 Run 取消意图下的 Interrupted→Cancelled；Run/attempt/意图三个数据库触发器保留原 Queued/Running 与 0098 续读分支，不开放一般 Interrupted 转换。控制状态、原 Job 取消和清当前故障同事务，不生成 outcome/publication/receipt；不可变历史及既有结果保持。
- **实际验证**：旧 public submit 在已落库后返回错误的运行红例已记录；最终应用 13 个唯一用例取得 PASS，涵盖已受理准备失败、same-key/unknown/new-key、无调度回执、真实只读数据库故障、取消/重开/重放、原 Queued/Running/续读边界。imports Rust 往返 4/4、Desktop 相关 11/11、前端 43/43 及 typecheck/定向 lint/format 通过；四包严格 library Clippy 和相关模块/函数/测试布局、SQL/SQLite/门面、文档守卫通过。最后一次只补一个实际 intent-trigger 缺口及两条旧意图正例，不重复已通过集合；未执行工作区 Nextest/release。

**专项 L（P2，用户 5）：逻辑目录摘要绑定实际子文件身份**

- **已复核边界**：[snapshot_bound_file](file:///d:/process/forensic/crates/evidence-access/src/digest_service/identity.rs#L121-L165) 已固定入口 generation/revision/capture，但 LogicalDirectory 的实际 child 只在 `hash_metadata` 时采样；[PendingResults::finish](file:///d:/process/forensic/crates/evidence-access/src/digest_service/results.rs#L22-L34) 最终仅验证原 scope。[acquire_catalog_scope](file:///d:/process/forensic/crates/evidence-access/src/source_runtime/content/registered.rs#L148-L182) 目前仅添加 RAW/E01 backing paths，没有该逻辑 child。因此只改 child 而不换目录/来源/租约时，采样后返回前变化可能继续 stale=false。这是 F 已披露边界的新专项，不是目录代际修复回退。
- **复用与所有权**：[bind_file](file:///d:/process/forensic/crates/app-services/src/evidence_tasks/input.rs#L196-L241) 已经从受控文件 ID/context 取得逻辑文件或 archive backing path，并以 `with_backing_files` 绑定。将可共用能力放回已有 evidence-access/source-kernel 所有者，任务输入与摘要共用，不反依赖 app-services 私有 helper。采样前绑定、返回前复核同一物理观察，并持续持有原 catalog scope；不按裸 ID 重开当前代、不在返回前重新采样替代原绑定。处理现有 `Arc::get_mut` 约束，不跳过分享检查。
- **验收**：真实摘要先确认当前，确定性在 metadata 采样后/finish 前改写该实际 child，保持 catalog generation/revision/租约不变，旧请求返回 evidence_changed；覆盖替换/删除、等长改写恢复 mtime 与共享冲突规则、正常不变 child、空结果及来源级混合结果。保留等摘要目录 successor、F 换代/撤销/删除回归和实际内容摘要回归。只做身份复核，不整文件重哈希、不修改 USN，普通权限/I/O/不支持身份保原 typed 原因。

- **独立提交验收（已完成）**：`c183e3f61` 将实际文件身份绑定归回证据访问所有者，摘要查询与任务输入共用；保持原目录 scope 到返回前复核。作者专项 17/17 通过，主树实际摘要发布 1/1、任务协议 11/11 通过；受影响 evidence-access/app-services 严格 library Clippy 通过。原 F 目录代际保持不回退，普通 I/O 与不支持身份未泛化为证据变化。

**专项 M（P2，用户 6）：Desktop/MCP 目录查询共有校验与结果组装**

- **已复核链路**：Desktop [evidence::rows](file:///d:/process/forensic/crates/app-services/src/evidence/catalog.rs#L53-L63) 传完整 FileRowsRequest；MCP [list_files](file:///d:/process/forensic/crates/mcp-adapter/src/list_files.rs#L7-L25) 另调底层 file_page，仅 parent/offset/limit；[数据源列表](file:///d:/process/forensic/crates/mcp-adapter/src/data_sources.rs#L32-L40) 绕过现成 evidence::sources。metadata 已共用应用入口，不重列待修。MCP 当前协议未开放排序/隐藏参数，不能写成已吞用户字段或当前结果必然不同。
- **范围与验收**：数据源先接已有 sources，保留 active-case、summary 脱敏和无 host path 输出。文件分页共用来源归属/版本校验、固定 reader/scope 生命周期、全局 IDs/evidence refs、摘要、总数/truncated 组装和必要同快照读取，不只是两个入口继续各调不同底层链。保留 Desktop parent=None 空页、完整排序/隐藏选项，与 MCP 显式来源根目录、既有默认和 200 上限差别，不顺手扩 schema。相同源/目录/等价选项结果一致；MCP 来源根可列；跨源父 ID、未就绪、过期/换代均按同规则拒绝；原 hidden/system、排序及双源同 local ID 回归保留。

- **独立提交验收（已完成）**：`37edb228e` 收敛应用目录/来源入口，来源固定 reader 已有快照与计数/分页同次查询，保留 MCP 来源根和 Desktop 筛选差别。作者新回归 8/8 通过；主树十条既有 listing/sort/reference/source 脱敏消费者通过，受影响四包及新 MCP 测试严格 Clippy 通过。与第 5 项文件绑定导出合并保并集，不重跑无冲突核心八例。

**专项 N（P3，用户 7）：摘要入口确认失效统一返回 evidence_changed**

- **已复核链路**：[results.rs](file:///d:/process/forensic/crates/evidence-access/src/digest_service/results.rs#L43-L55) 入口解析直接 `?` 经 From<FileServiceError> 包成 DigestServiceError::File，外层 code/user_message 不透传其明确失效原因，后续才用精确分类器。更早 acquire_catalog_scope 还可能先经 `DbError::System(error.to_string())` 丢 typed cause，不能靠 message matching 弥补。
- **范围与验收**：先在所有者边界保留可识别失效类型，再统一已确认 stale revision/generation、SourceInvalidated/明确撤销的稳定 evidence_changed 与刷新/重选提示；普通 NotReady、权限/共享/USN 不支持、损坏数据/DB、错误引用种类及不能确认为过期的缺失继续原错误语义，不泛化所有 File/Io/System。回归覆盖调用前已过期、解析后/指纹前、采样后/返回前和显式撤销，Desktop/MCP 检查实际 code/category/脱敏提示；PermissionDenied、SharingViolation、不支持身份、真实 DB 故障不能误映射。F 已完成的版本持有行为不变。

- **独立提交验收（已完成）**：`dc4aa7c4c` 在实际错误所有者保留 typed scope I/O 原因，统一精确失效分类与静态刷新/重选提示，MCP 仅处理现有 Digest(EvidenceChanged) 分支。核心 22/22 通过；主树 Desktop codec 两例、MCP 包装两例均通过，受影响 library 与新 MCP target 严格 Clippy 通过。普通 I/O、数据库与同文案 System 负例保留，未添加不存在的 MCP 摘要历史工具。

**专项 O（P3，用户 8）：按用例明确门面命名并审真实导出职责**

- **已复核**：[cases.rs](file:///d:/process/forensic/crates/app-services/src/cases.rs#L3-L36) 将 settings/log/governance 与案件能力聚合，`cases::load` 实为全局 app-settings；[导入调度](file:///d:/process/forensic/apps/desktop/src-tauri/src/commands/import/schedule/request.rs#L17-L42) 与两条 settings 命令共三个真实生产调用。新 facade guard 验证深度/数量和路径形状，不证明职责聚合合理；不能以通过它代替 API 审核。
- **范围与验收**：先仅命名导出 `load as load_app_settings`、`save as save_app_settings`，原子迁移真实调用及现有测试，不搬文件、不加包装/新 pub module、不保留旧模糊入口。保留缺文件时创建 cases 目录但不写配置 JSON、严格解析/验证错误、默认值和原子替换语义。AppSettings/SettingsError 及日志/治理有真实消费者，不因当前生产未直呼就删除健康 API。原设置往返/无效不覆盖/损坏报错、Desktop codec、公开 API inventory/旧入口拒绝、strict Clippy 与 facade guard 验收；此项后续独立执行，不改冻结门面行为。

- **独立提交验收（已完成）**：`d40a91b5c` 仅把设置读写命名为 `load_app_settings` / `save_app_settings`，迁移三个真实生产调用及两个既有测试文件。应用设置三例和 Desktop codec 两例共 5/5 通过，定向格式、diff 及旧模糊入口库存核查通过；设置实现、默认值、缺配置初始化、错误和原子保存不变。最终受影响壳层编译与门面守卫随 Stage 3 收尾核验，不额外扩大到工作区测试。

**Phase 3.2 本笔提交收尾：新文件索引与干净树验收**

- 20:08 审计快照有 22 个新 Rust/PowerShell 文件仍未跟踪、无新增 stage，包括 runs/intake/cases 等门面和 facade 主/共享 guard；当前是等待验收后的暂存状态，没有“提交已遗漏”或“CI 已失败”的证据。CI 已引用这些文件，正式提交必须与调用者一起纳入。
- 唯一仓库作者显式 stage 本阶段新增/删除/改动的模块、调用者、CI 与文档，不含 AGENTS/.codegraph/无关路径；逐项 `git ls-files --error-unmatch`，核验 stage blobs 与已验证字节一致，`git diff --cached --check/stat` 及新增/删除配对。清单从最终 staged tree 导出，不用硬编码 22 代替实际事实。
- 从最终 staged tree 或本地 commit 创建不含原工作区未跟踪源码的隔离干净检出，运行至少 Cargo check 与 facade normal guard，记录 tree/commit SHA 和准确命令；不可复制未跟踪源码“补齐”。若之后修改文件，更新 stage 并重验相应范围，最终 commit tree 必须与验收树一致。此项是本 facade 收尾必过项，不能仅作为后续待办或预写已完成。

**不可回退的既有改动与推广准则**：调查步骤查询继续把分页版本与数据放在同一个只读快照内（`dc849ca`）；推广到同类版本/游标查询时，必须把“版本校验”和“该页数据读取”放进同一 `with_read_snapshot`，不能只替换连接类型。快照外的跨来源证据查询还须持有同一 `SourceReadScope` 并在返回前校验其有效性。Hex 重试继续使用原始 `EvidenceRef` 请求元数据（`5ffe5ea`），不得恢复按裸 ID 静默切换到当前目录的路径。上述全部专项均须保留这两条约束及原回归。

### Stage 4：中层依赖压平、壳层收束与守卫固化

**阶段目标**：消除桌面壳层与上层服务的越层依赖，彻底清零上层直连 `fs-*`/`image-*`，将最长内部依赖链从 13 层压平至 `<= 9–10 层`（并锁死底层驱动白名单与 CI 守卫）。

#### Stage 4 实施记录（2026-12-19）

依赖守卫在 56 个工作区成员中识别出 179 条生产依赖边。桌面直接内部依赖从 22 个降至白名单内的 10 个，5 个上层包的 16 条驱动直连已清零，最长链从 13 个节点降至 10 个。统计合并所有目标和可选特性的普通与构建依赖，按包身份去重，排除仅用于开发的依赖。

- 桌面保留运行时接线和事件适配。`app-services` 负责作业准入、结算及嵌套导入，`emulation-services` 负责固件识别。
- `evidence-access` 统一提供驱动读取、目录构建与导入预检。`source-reconstruction` 负责派生目录的处理声明，`source-kernel` 提供步骤记录。
- `structure-runtime` 编排原生处理、时间线投影与 Linux 集群摘要，按需调用 `analysis-core` 获取分析事实。`import-core` 保留索引策略和发布能力，`source-reconstruction` 不再依赖 `import-core` 或 `analysis-core`。
- 移除上述依赖后，MCP 经 `app-services` 仍形成 11 个节点的路径。新增 `case-operations` 定义文件、查询和任务接口，桌面注入 `app-services` 的实现。`mcp-adapter` 只在测试中依赖该实现。
- 后端工作流 `ci-backend.yml` 直接运行四组守卫及负例自测。`run-ci-native.ps1` 负责执行单条原生命令。依赖图达标仅覆盖结构验收，完整回归范围见第 6 节。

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
| **Stage 3** | `check-crate-facade-guard.ps1`、`check-module-size.ps1`、`check-rust-function-size.ps1`、`check-dead-code-allow-guard.ps1` | `cargo nextest run --workspace` | `check-doc-drift.ps1`、`check-doc-archive.ps1` | 保留全量 release check；Windows 宿主使用 [实际插件回归与 release 构建](../scripts/README.md#parser-plugins)，不验收未随仓库提供的解析器 DLL |
| **Stage 4** | `check-layer-fanout-guard.ps1`、`check-stage4-service-boundary.ps1`、`check-stage5-parser-boundary.ps1`、`check-workspace-dep-hygiene.ps1` + 全量守卫 `-SelfTest` | `cargo nextest run --workspace` 与完整 `scripts/run-ci-native.ps1` | `pnpm build` + 全量前端测试与 `check-frontend-ui-boundary.ps1` | 运行 `scripts/check-benchmark-regression.ps1` 与 `scripts/run-webview2-media-smoke.ps1` |

## 7. 执行顺序与风险控制

1. **严格串行阶段、阶段内原子提交**：按 `Stage 1 → Stage 2 → Stage 3 → Stage 4` 推进；每个 Phase/Stage 在门禁全绿后即时提交，不遗留半迁移双轨。
2. **先立守卫红线，再锁边界**：Stage 1.1 即刻落地 `check-proto-evidence-ref-guard.ps1` 并接入 `run-ci-native.ps1`；后续各阶段同步引入对应守卫逐步收紧。
3. **禁止“顺手改造”**：每一阶段严格守住文档标注的“允许改动 / 禁止改动”边界。
