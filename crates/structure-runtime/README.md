# Structure Runtime

统一运行请求、能力发现、活动执行、目标发布和来源关联由本包负责。
桌面及应用层通过公开服务提交和查询运行；原生解析、reader、目录构建和结果存储
继续使用各自所属包的现有组件。

## 模块职责

| 公开模块 | 职责 |
| --- | --- |
| `structure_import_service` | 组织导入请求、登记输入、发布导入结果 |
| `structure_intake_service` | 授权输入、捕获来源元数据及保存准备结果 |
| `structure_run_service` | 提交和执行统一运行 |
| `structure_run_control_service` | 启动、取消、重试和Job结果发布 |
| `structure_run_query_service` | 查询运行、活动、目标、覆盖度及receipt |
| `structure_run_event_service` | 按运行范围查询事件 |
| `structure_runtime` | 注册操作、绑定能力、维护DAG、执行活动及提交结果 |
| `evidence_lineage` | 发布固定版本来源关系和执行证明 |
| `evidence_lineage_service` | 有界查询来源关系 |

模块声明以 `src/lib.rs` 和各模块根文件为准。
应用层通过 `RuntimeCapabilityPort` 提供实际事件、进度、Profiler及解锁后reader能力。
核心依赖 `source-reconstruction` 的原生重建用例；该包继续拥有MD、LVM、Btrfs等实际物化组件。

默认来源运行通过`native-topology`活动消费已发布Linux目录或Ceph元数据能力。
活动复用原生事实收集器，独立封存来源捕获、scope、成员、关系及文件依据。
现有lineage分页发布在同一事务中保存语义版本、支持/执行关联、账本记录和读取投影；
拓扑活动失败保留已经发布的目录和文件。
显式内容目标继续按其自身能力执行。

`provenance_assertions` 已退役，拓扑断言事实仅保存在规范的 `0083_evidence_lineage`（`provenance_assertion_versions`）。
`linux_topology_*`、来源环境索引和 `analysis_object_links`（已移除 `provenance_assertion_id`）继续供现有查询使用，
共享 scope 按来源更新成员，不清除其他来源的投影。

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
