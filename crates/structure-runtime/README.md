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
