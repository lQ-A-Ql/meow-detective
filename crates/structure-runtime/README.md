# Structure Runtime

统一运行请求、能力发现、活动执行、目标发布和来源关联由本包负责。
桌面及应用层通过公开服务提交和查询运行；原生解析、reader、目录构建和结果存储
继续使用各自所属包的现有组件。

## 模块职责

| 公开模块 | 职责 |
| --- | --- |
| [`intake`](src/intake.rs) | 授权并登记输入、提交导入和处理请求、恢复清单、发布导入结果 |
| [`runs`](src/runs.rs) | 提交和控制运行、查询活动与事件、执行原生分析和时间线投影 |
| `structure_runtime` | 注册操作、绑定能力、维护依赖图、执行活动及提交结果 |
| `evidence_lineage_service` | 按范围查询来源关系 |

模块声明以 `src/lib.rs` 和各模块根文件为准。
应用层通过 `RuntimeCapabilityPort` 提供实际事件、进度、Profiler及解锁后reader能力。
核心依赖 `source-reconstruction` 的原生重建用例；该包继续拥有MD、LVM、Btrfs等实际物化组件。

默认来源运行通过 `native-topology` 活动读取已发布的 Linux 目录或 Ceph 元数据。
`lineage_adapter` 向独立的 [`evidence-lineage`](../evidence-lineage/src/lib.rs) 包提供运行数据。
该包按页发布证据关系和执行证明。每页在同一事务中保存语义版本、支持与执行关联、账本记录和查询投影。
拓扑活动失败时保留已经发布的目录和文件。显式内容目标按自身能力执行。

拓扑断言版本保存在 `provenance_assertion_versions`。`topology_scopes`、`topology_memberships`
和 `topology_edges` 按范围组织成员与关系，`topology_snapshot_heads` 指向当前快照。
共享范围按来源更新成员，保留其他来源的投影。表定义见
[证据关系](../persistence-sqlite/src/migrations/scripts/lineage.sql)、
[拓扑](../persistence-sqlite/src/migrations/scripts/topology.sql)和
[快照](../persistence-sqlite/src/migrations/scripts/topology/snapshots.sql)。

## 能力与验证

生产能力映射、支持边界、测试和独立oracle集中记录于
`testdata/governance/structure-runtime-production-capabilities.json`。
`tests/production_capability_manifest.rs` 复用实际注册表和syn解析结果检查对应关系；
输出producer集合从现有parser映射取得，最低family基准独立保留。

测试正文位于本包 `tests/`。私有函数测试仅通过所属 `tests/unit/` 桥接；
应用及桌面测试保留真实生产入口和具体能力端口。
执行验证时仅选择受影响测试目标或名称，Windows链接使用Visual Studio开发环境，
TEMP/TMP和测试案件使用仓库忽略目录。

文件清单直接通过 `rg --files crates/structure-runtime` 查询。
公开目标由本包 `Cargo.toml` 和Cargo实际目标决定。
目标选择及发布说明见 `src/structure_runtime/target_control/INTEGRATION.md`。
