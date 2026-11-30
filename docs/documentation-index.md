# Meow~Detective 技术文档索引

## 1. 收录边界

Git 仅收录可长期维护的支持矩阵、IPC/数据契约、安全边界、验证基线和依赖治理文档。
架构、模块设计、开发计划、算法研究、开发日志、阶段汇报、审计过程稿、真实样本运行记录、
benchmark 输出、release drill、roadmap、runbook、walkthrough 和编辑器状态由工作站本地保存，
不进入版本库。仍在执行的 SQLite + Fjall 修复登记作为长期维护记录单独收录。

文档保留白名单由根目录 `.gitignore` 维护；`scripts/check-doc-archive.ps1` 验证没有被忽略的
过程文档残留在 Git 索引中，并对所有保留文档执行严格 UTF-8 校验。

## 2. 契约与支持边界

| 主题 | 文档 |
|---|---|
| IPC 事件 | `docs/ipc-event-contract.md` |
| Parser 支持矩阵 | `docs/parser-support-matrix.md` |
| 已知不支持格式 | `docs/known-unsupported-formats.md` |
| PST/OST/mbox 支持契约 | `docs/pst-ost-mbox-support.md` |
| Expected JSON | `docs/expected-json-contract.md` |
| 插件开发契约 | `docs/plugin-development-contract.md` |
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
| 依赖治理 | `docs/dependency-advisory-policy.md`、`docs/dependency-decisions.md` |
| EVTX 依赖决策 | `docs/evtx-dependency-decision.md` |
| BitLocker 依赖决策 | `docs/bitlocker-dependency-decision.md` |

## 4. 当前静态事实

| 事实 | 当前值 |
|---|---:|
| Rust workspace crate | 53 |
| Tauri commands | 172 |
| app-services source modules | 59 |
| SQLite repositories | 72 logical repositories |
| SQLite migration scripts | 79 |
| frontend test files | 174 |

| 路径 | 数量 |
|---|---:|
| `frontend/src/app/pages/*.tsx` | 12 |
| `frontend/tests/**/*.{test,spec}.{ts,tsx}` | 174 |
| `apps/desktop/src-tauri/src/commands/**/*.rs` | 172 |

应用服务能力包的源码预算由 `scripts/baselines/crate-budget-policy.csv` 管理。2026-11-30 按职责检查后的统计如下；源码预算在当前行数基础上预留 10%，向上取整至 100 行。内部依赖数量预算、责任人和有效期由同一策略文件管理。

| 模块包 | 职责 | 生产源码行数 | 源码预算 |
|---|---|---:|---:|
| `analysis-core` | 分析候选、提取、平台摘要与并行读取会话 | 31694 | 34900 |
| `evidence-access` | 分层证据读取、原生目录遍历、结构访问与观测 | 32840 | 36200 |
| `import-core` | 目录构建准入、来源发布、处理阶段与投影 | 18701 | 20600 |
| `source-kernel` | 来源运行期、读取作用域、存储清单、缓存、资源预算与任务执行 | 11327 | 12500 |
| `source-reconstruction` | 集群与派生来源重建、恢复、挂载、通用结构执行与事实查询 | 22159 | 24400 |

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
