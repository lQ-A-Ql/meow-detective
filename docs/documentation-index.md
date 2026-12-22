# Meow~Detective 技术文档索引

## 1. 收录边界

Git 仅收录可长期维护的支持矩阵、IPC/数据协议、安全边界、验证基线和依赖治理文档。
架构、模块设计、开发计划、算法研究、开发日志、阶段汇报、审计过程稿、真实样本运行记录、
benchmark 输出、release drill、roadmap、runbook、walkthrough 和编辑器状态由工作站本地保存，
不进入版本库。仍在执行的 SQLite + Fjall 修复登记作为长期维护记录单独收录。

文档保留白名单由根目录 `.gitignore` 维护；`scripts/check-doc-archive.ps1` 验证没有被忽略的
过程文档残留在 Git 索引中，并对所有保留文档执行严格 UTF-8 校验。

## 2. 协议与支持边界

| 主题 | 文档 |
|---|---|
| IPC 事件 | `docs/ipc-event-contract.md` |
| 案件生命周期统一数据流协议与验收 | `docs/case-lifecycle-dataflow-protocol.md` |
| 分析提取调度与资源所有权 | `docs/analysis-extraction-scheduling.md` |
| Parser 支持矩阵 | `docs/parser-support-matrix.md` |
| 已知不支持格式 | `docs/known-unsupported-formats.md` |
| PST/OST/mbox 支持规范 | `docs/pst-ost-mbox-support.md` |
| Expected JSON | `docs/expected-json-contract.md` |
| 插件开发规范 | `docs/plugin-development-contract.md` |
| LV 映射与 MD RAID 开发 | `docs/lv-mapping-and-mdraid-development.md` |
| 检材3 LV/RAID 分析结论 | `docs/lv-raid-evidence-analysis.md` |

镜像适配器的公开口径集中在 Parser 支持矩阵：它说明 E01/EWF、单文件 RAW/dd/img、
ISO9660/Joliet 和受限 flat VMDK 的输入路由、验证等级、组合方式与 fail-closed 边界。
`DataSourceKind::Raw` 是历史兼容的存储类型，不代表所有虚拟磁盘容器都按裸字节读取。

制品查询使用后端不透明游标分页。游标绑定案件、family、当前数据源集合、每个 source
的 revision/high-water/count 以及已消费排序键；跨源合并的顺序固定为创建时间、数据源
ID、制品 ID。数据源集合、revision 或快照计数变化会使游标失效，服务返回 typed
invalid-input，而不是静默拼接不同快照。仍需支持的 offset 请求由同一游标算法分段消费，
不再保留独立的 offset 合并实现；新列表页面应优先使用 `nextCursor`。

## 3. 验证、安全与依赖治理

| 主题 | 文档 |
|---|---|
| 验证信任模型 | `docs/validation-trust-framework.md` |
| Benchmark 模型 | `docs/benchmark-baseline.md` |
| 错误模型 | `docs/error-taxonomy.md`、`docs/error-classification-manual.md` |
| 导出与媒体安全 | `docs/export-and-media-safety.md` |
| MCP 安全模型 | `docs/mcp-security-model.md` |
| 磁盘取证优化开发文档 | `docs/disk-forensics-optimization-development.md` |
| SQLite + Fjall 审计与修复登记 | `docs/database-fjall-audit-20261103.md` |
| 案件数据流与调度生命周期审计 | `docs/dataflow-lifecycle-audit-2026-12-12.md` |
| 模块封装与数据流协议修复方案 | `docs/architecture-audit-remediation-2026-12-15.md` |
| 依赖治理 | `docs/dependency-advisory-policy.md`、`docs/dependency-decisions.md` |
| EVTX 依赖决策 | `docs/evtx-dependency-decision.md` |
| BitLocker 依赖决策 | `docs/bitlocker-dependency-decision.md` |

持久层封装检查入口：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check-sqlite-encapsulation-guard.ps1 -SelfTest
powershell -ExecutionPolicy Bypass -File scripts/check-sqlite-encapsulation-guard.ps1
```

该守卫覆盖生产、开发、构建和目标特定的 `rusqlite` 依赖，限定两个持久层所有者与两个证据 SQLite 解析器，并检查公开裸连接与任意 SQL 执行入口。它与编译器负例测试共同验证不透明会话边界。

Crate 门面检查入口：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check-crate-facade-guard.ps1 -SelfTest
powershell -ExecutionPolicy Bypass -File scripts/check-crate-facade-guard.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-layer-fanout-guard.ps1 -SelfTest
powershell -ExecutionPolicy Bypass -File scripts/check-layer-fanout-guard.ps1
```

门面守卫限定核心 crate 顶层模块数量和嵌套模块公开面，并扫描生产、测试、benchmark、example 与 Cargo 目标的跨 crate 深路径。别名、共享 `#[path]` helper 按实际编译上下文解析；只有已核验 rustc harness 的自有编译负例可保留故意无效路径。守卫不展开宏或计算 cfg，Rust 编译器与会话契约测试仍是可见性验证依据。

## 4. 当前静态事实

| 事实 | 当前值 |
|---|---:|
| Rust workspace crate | 55 |
| Tauri commands | 160 |
| app-services source modules | 32 |
| SQLite repositories | 79 logical repositories |
| SQLite migration scripts | 106 |
| frontend test files | 205 |

| 路径 | 数量 |
|---|---:|
| `frontend/src/app/pages/*.tsx` | 12 |
| `frontend/tests/**/*.{test,spec}.{ts,tsx}` | 205 |
| `apps/desktop/src-tauri/src/command_handler.rs` | 160 |

SQLite migration scripts 总计跨两个存储所有者：`crates/persistence-sqlite/src/migrations/scripts/` 有 81 个案件/案件图谱脚本，`crates/persistence-source/src/migrations/scripts/` 有 25 个来源/staging 脚本。来源迁移注册与执行由 `persistence-source` 管理，不再从案件迁移目录加载。

能力边界由模块可见性、依赖方向和资源所有权约束。源码体积由模块与函数守卫检查；资源预算由运行时准入管理。

治理事实源：

- `testdata/governance/v2-known-limitations.json`
- `testdata/governance/v2-verification-catalog.json`
- `testdata/governance/v2-benchmark-baseline.json`
- `testdata/governance/v2-security-taxonomy.json`
- `testdata/governance/v2-release-policy.json`

静态事实变化时同步更新本文档和 `README.md`，并运行：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check-doc-drift.ps1
powershell -ExecutionPolicy Bypass -File scripts/check-doc-archive.ps1
```

支持矩阵或适配器行为变化时还必须同步检查：

```powershell
cargo test -p evidence-core --lib
cargo test -p evidence-block
cargo test -p app-services --lib
pnpm --dir frontend typecheck
```

这些命令覆盖 reader 的字节/seek 语义、物理块 provider、导入预检查、应用路由和前端
入口；真实镜像只通过受控环境变量进入 ignored 回归，不提交到仓库。

## 本地文档分类（未入库）

以下目录仅保存在工作站本地：

| 目录 | 内容 |
|---|---|
| docs/architecture | 架构模型、模块架构、前端边界与状态管理、Mermaid 图 |
| docs/storage | 存储源 revision、存储结构核心设计、数据库/Fjall 设计与读写策略 |
| docs/forensics-design | Android、BitLocker、Ceph/CephFS、Linux/PVE 集群、镜像挂载、关联分析等专题设计 |
| docs/import-design | 嵌套证据导入优化设计与开发计划 |
| docs/guides | 工程开发指南、插件作者指南、插件 ABI 设计 |
| docs/real-sample-regression, benchmark-results, runbooks, walkthroughs | 运行记录与操作手册 |
| docs/archive | 历史审计、计划、日志（非当前事实源） |

2026-12-20 清理：已删除已完成阶段设计（V4/V5 计划、backend Stage3-6、Ceph Stage2-5）、一次性验收/评审、旧前端 v3 设计、release-drill、autopsy/compose/superpowers 过程文档。
