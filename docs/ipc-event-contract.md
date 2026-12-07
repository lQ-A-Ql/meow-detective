# IPC 事件协议

## 集群结构与派生 LVM 启动介质

`get_infrastructure_graph` 返回统一的结构与网络图。每个节点包含
`sourceIds` 和 `evidence[]`，每条关系包含 `evidence[]`。
`InfrastructureEvidence` 记录 `dataSourceId`、可选 `evidenceRef`、
可选 `sourcePath`、可选 `lineNumber`、`parser` 和 `assertionKind`。
图中的 `sourceId`/`targetId` 是对象标识；证据中的 `dataSourceId`
是数据源标识。文件导航使用完整 `EvidenceRef` 中的来源修订、目录代次与文件标识，
跨来源关联比较完整引用。`InfrastructureNetworkFact` 同时保留显示用的 `fileId`
和可验证的 `evidenceRef`。
网络关系来自已发布的配置事实，图查询保持只读。

`Preflight.mediaPlan` 在派生 LVM 启动预检中返回介质集合、
`bootDataSourceId`、`firmware` 和 `blockers`。
每块介质包含 `dataSourceId`、`name`、`kind`、`sourceRevision`、
`logicalBytes`。`blockers` 非空时服务拒绝创建会话。
父来源 revision 与读取作用域在预检和会话启动时验证；
父来源退出使用范围时，同时释放依赖它的仿真会话。
权威 Schema 位于 `proto/meow/emulation/v1/emulation.proto` 与
`proto/meow/infrastructure/v1/graph.proto`；边界转换位于
`crates/transport/src/emulation/` 与 `crates/transport/src/infrastructure_graph.rs`。
前端 `frontend/src/types/emulation.ts` 与 `frontend/src/types/infrastructure.ts`
从生成类型派生视图模型，API 分别位于 `frontend/src/lib/api/emulation.ts` 与
`frontend/src/lib/api/infrastructure.ts`。
上述扩展复用现有命令与事件主题。

集合准备与来源导入使用文件身份、大小、时间及登记版本校验。
来源 revision 的 `logicalSha256` 与 `logicalSha256Status` 在未执行主动哈希时
分别为缺失与 `missing`。准备阶段不会计算整盘或分块内容哈希，
也不会为生成这些摘要扫描全部证据字节。原生文件系统与镜像格式的校验规则继续生效。

## Artifact 与 Timeline 条目分页

`GetArtifactRowsRequest` 和 `GetTimelineRequest` 的 `offset` 接受 0 至 10000，
超过上限返回 `INVALID_INPUT`。应用服务的对应分页入口执行相同校验。
继续读取时，将响应中的 `nextCursor` 传入 `cursor`，同时将 `offset` 设为 0。
游标仍校验案件、数据源集合、筛选条件及存储版本。

## PNG carving 任务与字节地址

PNG carving 复用 `start_evidence_task` / 查询 / 取消链路，任务输入使用 `carvePng` 分支；
不新增事件 topic。读取命令为 `search_carved_artifacts`、
`read_carved_artifact_range`、`export_carved_artifact`。
权威 Schema 位于 `proto/meow/carving/tasks/v1/tasks.proto` 与
`proto/meow/carving/actions/v1/actions.proto`；任务封装位于 `proto/meow/tasks/`，
边界转换位于 `crates/transport/src/carving_actions.rs`。
`frontend/src/types/carving.ts` 从生成类型派生，公开 API 位于
`frontend/src/lib/api/carving.ts`。
`offset`、介质 `length`、`scannedBytes` 和 `bytesWritten` 在 Raw IPC 中使用
`uint64`，TypeScript 保持 `bigint`；范围请求的 `length` 为 `uint32`，
读取结果的 `bytes` 为 `Uint8Array`。外部 ProtoJSON 映射使用十进制字符串和 Base64。
查询 cursor 绑定 source、query、source revision 和 artifact revision；
来源替换或新增制品后旧 cursor 返回失效错误。
任务摘要最多附带 128 个完整结果和 64 个拒绝样本，其余通过分页查询读取。
已校验批次可保留于取消/失败后；任务失败或取消不会发布 completed，也不更改导入 Ready。

事件的唯一 Schema 位于 `proto/meow/events/`。`EventFrame` 包含 `event_id`、`timestamp` 和互斥 `payload`，Rust 与 TypeScript 类型由同一份 Schema 生成。

前端通过 `subscribe_events` 注册一个 `Channel<ArrayBuffer>`，后端 `EventStreams` 持有订阅所有者并发送 Protobuf Binary。`unsubscribe_events`、订阅替换、应用退出及发送失败都会释放原订阅。事件回调解码或订阅者发生错误时结束当前订阅并交付原错误，避免消息序号停止推进。现有 `EventBus` 继续负责进程内分发；`EventTopic` 从生成的 payload 名称派生。

案件、任务、来源与 attempt 身份由对应生成消息显式携带。`uint64` 在 TypeScript 中保持 `bigint`，任务缓存按案件和任务标识共同隔离。

## Topic 一览

所有事件统一使用 `proto/meow/events/v1/events.proto` 中的 `EventFrame`。
`payload` 是互斥 oneof；`EventTopic` 由 payload 名称转换为 kebab-case 得到。
生成代码字段使用 camelCase，`uint64` 在 TypeScript 中保持 `bigint`。
表中 `lifecycle`、`imports`、`analysis` 分别指 `meow.events.lifecycle.v1`、
`meow.events.imports.v1` 与 `meow.events.analysis.v1` 包。

| Wire topic | `EventFrame.payload` | Proto 消息 | 主要字段 |
|---|---|---|---|
| `case-opened` | `case_opened` | `lifecycle.CaseOpened` | `caseId`、`caseName` |
| `case-closed` | `case_closed` | `lifecycle.CaseClosed` | `caseId` |
| `job-created` | `job_created` | `lifecycle.JobMessage` | `jobId`、`detail`、`caseId` |
| `job-started` | `job_started` | `lifecycle.JobMessage` | `jobId`、`detail`、`caseId` |
| `job-progress` | `job_progress` | `lifecycle.JobProgress` | `jobId`、`progress`、`detail`、`caseId` |
| `job-completed` | `job_completed` | `lifecycle.JobMessage` | `jobId`、`detail`、`caseId` |
| `job-failed` | `job_failed` | `lifecycle.JobMessage` | `jobId`、`detail`、`caseId` |
| `job-cancelled` | `job_cancelled` | `lifecycle.JobMessage` | `jobId`、`detail`、`caseId` |
| `data-source-imported` | `data_source_imported` | `lifecycle.SourceImported` | `caseId`、`dataSourceId`、`name`、`kind`、`jobId` |
| `artifact-added` | `artifact_added` | `lifecycle.ArtifactAdded` | `artifactId`、`artifactType` |
| `timeline-updated` | `timeline_updated` | `lifecycle.SourceProjection` | `caseId`、`dataSourceId` |
| `search-index-progress` | `search_index_progress` | `lifecycle.SearchIndexProgress` | `caseId`、`dataSourceId`、`indexedCount`、可选 `totalCount` |
| `partition-progress` | `partition_progress` | `lifecycle.PartitionProgress` | `jobId`、分区计数、`partitionProgress`、`caseId` |
| `import-phase-progress` | `import_phase_progress` | `imports.ImportPhaseProgress` | `jobId`、`caseId`、阶段、状态、指标、部分结果 |
| `import-partial-result` | `import_partial_result` | `imports.PartialResult` | `kind`、`scopeId`、`readyCount`、`freshness` |
| `job-cancellation` | `job_cancellation` | `imports.JobCancellation` | `jobId`、取消时间、状态、`safeToClose`、`detail` |
| `cache-index-status` | `cache_index_status` | `imports.IndexCacheStatus` | `cacheKey`、`state`、计数、`updatedAt` |
| `performance-report-ready` | `performance_report_ready` | `imports.PerformanceReport` | 摘要与指标列表 |
| `analysis-extraction-progress` | `analysis_extraction_progress` | `analysis.AnalysisExtractionProgress` | 运行身份、阶段、候选计数、工作阶段 |
| `file-extract-progress` | `file_extract_progress` | `analysis.FileExtractionProgress` | 操作身份、文件身份、阶段、写入字节 |
| `capability-status-changed` | `capability_status_changed` | `lifecycle.CapabilityStatusChanged` | 来源、能力、状态、修订、尝试标识 |
| `capability-progress` | `capability_progress` | `lifecycle.CapabilityProgress` | 来源、能力、尝试标识、完成量、阶段 |
| `structure-run-changed` | `structure_run_changed` | `lifecycle.StructureRunChanged` | 运行身份、序号、`run/activity/target` 范围 |

`file-extract-progress.phase` 依次使用 `preparing`、`copying`、`finalizing` 和终态。`finalizing` 表示证据字节复制完成，但仍在执行目标文件 flush、持久化同步和原子发布；终态为 `completed`、`completedWithWarning` 或 `failed`。进度事件按字节与时间双重节流，终态和阶段切换不丢弃。

## 修改事件消息

修改所属业务 Schema，运行 `scripts/generate-proto.ps1`，同步更新桌面转换与消费方。生成代码和描述符一并提交，使用生成一致性检查验证输出。

## 注册表浏览会话协议

注册表页的“原始键值”Tab 使用案件和数据源绑定的只读 Hive 会话。
浏览器支持基础 Hive 与 LOG1/LOG2 恢复视图；已删除 cell 不参与这两个视图。

权威 Schema 位于 `proto/meow/registry/browser/v1/browser.proto`；
Rust 业务类型位于 `crates/domain/src/registry_browser.rs`，边界转换位于
`crates/transport/src/registry_browser/`。`frontend/src/types/registryBrowser.ts`
从生成类型派生。`RegistryBrowserClient` 位于
`frontend/src/lib/api/registry-browser.ts`，通过 `apiClient` 调用以下已注册命令。
所有命令使用 `apiClient.requestProto` 发送 Raw Protobuf，响应通过 `oneof result`
携带业务消息或 `RpcError`。浏览结果通过各命令响应返回。

| 命令 | Proto 请求 / 业务结果 |
| --- | --- |
| `list_registry_hives` | ListHivesRequest / HivePage |
| `open_registry_hive` | OpenHiveRequest / HiveSession |
| `resolve_registry_key` | ResolveKeyRequest / KeyMetadata |
| `list_registry_subkeys` | ListSubkeysRequest / KeyPage |
| `list_registry_values` | ListValuesRequest / ValuePage |
| `read_registry_value_range` | ReadValueRangeRequest / ValueRange |
| `close_registry_hive` | CloseHiveRequest / bool |
| `search_registry_hive` | SearchHiveRequest / SearchPage |
| `locate_registry_search_hit` | LocateSearchHitRequest / SearchLocation |

- `view=base` 返回原始基础 Hive；`view=recovered` 按真实 REGF 脏页日志恢复。
  不支持 `merged`（层叠 hive 合成）或扫描任意历史日志片段。
- Hive 发现请求携带完整 `SourceRevisionRef`；打开请求直接使用发现结果中的 `fileRef`。
  会话及 Hive 描述保留完整文件引用；`BrowserSource` 携带
  `caseId/dataSourceId/fileId/sourceRevision/view/inputFingerprint`。
  所有 keyId、valueId、
  cursor 和 sessionId 都是来源/会话范围内的身份，不能跨会话复用。
- 已删除 Hive 返回 `code=deletedHive`、`category=unsupported` 和
  `recoverable=false`。页面显示对应的集中管理文案，MCP 保留该错误码及分类。
- 根键相对路径为 `""`；值名 `""` 表示确实存在的默认值。无默认值时不制造值行。
- `typeCode/typeName` 保留 VK 原生类型；`lastWriteFiletime` 与解码后的整数文本
  以十进制字符串保留精度。`cellOffset` 是 HBIN 相对偏移，不是整盘偏移。
- Coverage 的 `declaredCount` 表示集合声明数量，`returnedCount` 是本页返回数量，
  `skippedCount` 表示本页解析诊断中的缺失项，`status` 表示解析覆盖；分页是否继续
  由 `nextCursor` 决定。只在无后续页、无缺失、加载数等于声明数时呈现完整集合。
- 值列表不携带原始 payload；大值保留元数据行，选中后按窗口读取。range 的 offset
  是组装后值 payload 内的偏移，不能伪称为连续物理区间。Raw IPC 的范围内容使用
  `bytes`，前端保持 `Uint8Array`；`offset/totalLength/byteLength` 保持 `bigint`。
  `decodedText` 可以缺省，
  `rawOnly/partial` 不等于成功解码。
- 页大小 1–200（前端默认 100）、窗口 1–65,536 字节。单 Hive 上限 128 MiB，
  浏览器保留预算 256 MiB，最多 8 个会话；预算包含 cell bitmap 和每会话预留的
  16 MiB 元数据。恢复时另计 LOG1/LOG2 字节和 24 MiB 回放工作区，每个日志上限
  64 MiB，增长后的 Hive 仍限 128 MiB。分配前预留，打开和读取持锁，淘汰空闲快照无外部租借。
- 会话空闲 30 分钟过期；案件/数据源生命周期和 BitLocker generation 改变时失效。
  HivePage.sourceRevision 使用完整来源修订；发现和会话中的 `inputFingerprint`
  表示已验证输入。游标绑定来源、revision、键和
  列表类型。无会话时关闭幂等成功。键和值 ID 为已签发的不透明 token，不能传入
  任意 cell 偏移读取。失效后的 UI 清除值数据并提供重新发现、打开操作。
- 大值按 REGF 1.5+ 的 `db` 分段组装；每段最多 16,344 字节，窗口最多 64 KiB。
  所有分段边界验证后才返回 payload，参考 [REGF 格式文档](https://github.com/libyal/libregf/blob/main/documentation/Windows%20NT%20Registry%20File%20%28REGF%29%20format.asciidoc)。
- 键树和值表按需加载，键树 DOM 虚拟化；路径定位会翻过中间子键页。筛选明确限定
  已加载节点；`search_registry_hive` 提供会话内完整 Hive 检索，结果通过
  `locate_registry_search_hit` 定位键和值。
- `diagnostics` 使用稳定代码；可选字段保持存在性，未知枚举值在边界返回错误。

### LOG1/LOG2 恢复与来源

恢复视图只回放同一案件、同一数据源和同一证据目录中的同名 `.LOG1/.LOG2`。
发现按含分区前缀的精确证据路径进行，不依赖名称分组或尚未完成的 parent 图；每个
日志槽最多读取两个候选用于识别歧义。使用日志前校验 `regf` 头、XOR-32、Hive 身份、
序列资格，以及 HvLE 记录的两个 Marvin64 校验值。旧式 `DIRT` 位图也支持。日志选择
遵循序列而非文件名；拒绝冲突记录，序列缺口只保留验证通过的前缀并标为 partial。

健康 Hive 的日志不回放，返回 `recovery.status=notNeeded`，基础与结果哈希一致。
零字节日志占位文件不被当作有效记录。无法取得任何可用恢复记录时，打开请求返回
`recoveryFailed`，安全详情携带业务 `RegistryRecovery`，通过 `RpcError.details`
传递；前端恢复模型验证字段并保留日志长度的完整整数精度。
成功/部分恢复会话则携带可选 `recovery` 字段。来源包含实际文件 ID、证据路径、SHA-256、
格式、起止序列及应用记录/页计数；基础与派生快照哈希分别保存。此状态是全快照来源，
不声称每一个值字节都由日志覆盖。

恢复采用内存快照，原 Hive 与日志始终只读；不启用 Windows 的损坏 hive bin 自愈或
历史片段雕刻。恢复后校验 hive bins、allocated-cell 边界与根键，失败则不返回派生视图。
格式依据 [REGF transaction log specification](https://github.com/msuhanov/regf/blob/master/Windows%20registry%20file%20format%20specification.md)。

`frontend/tests/features/registry-browser/recovery-codec.test.ts` 使用真实 Protobuf
往返验证恢复来源、日志长度与可选字段；`recovery-failure.test.ts` 验证安全错误详情。
source/view/session 均进入导航、值和范围缓存键。
`registry_log_service` 验证来源、视图隔离和缓存复用；`registry_log_e01` 为私有 opt-in
回归，设置 `FORENSICS_E01_FIXTURE` 与 `FORENSICS_REGISTRY_LOG_VERIFICATION` 后运行
`--ignored`。其中受控脏副本与原始样本明确区分，输出以 create_new 写入独立路径。
`crates/app-services/tests/support/verify_registry_logs_yarp.py` 可独立比对这批输出；
传入 `--verification-root`、`--reference-file`（YARP 的 RegistryFile.py）和新的
`--report` 路径。参考源码必须匹配脚本中固定的 SHA-256；不自动下载，不覆盖已有输出。
此对照针对 HvLE 样本；DIRT、序列回绕、校验失败和冲突规则由合成解析回归覆盖。

协议验证入口为 `crates/transport/tests/registry_browser_contract.rs` 与
`frontend/tests/lib/api/registry-browser-protobuf.test.ts`，覆盖真实二进制往返、
完整文件引用、来源修订、范围字节、枚举和字段存在性。

服务回归位于 `crates/app-services/tests/registry_browser_service.rs`。真实样本回归
`registry_browser_e01` 默认忽略；显式设置 `FORENSICS_E01_FIXTURE` 后使用 `--ignored`。
可通过 `FORENSICS_REGISTRY_BROWSER_REPORT` 和 `FORENSICS_REGISTRY_BROWSER_ORACLE_DIR`
指定报告及独立比对副本输出，文件均以 create_new 写入，原始镜像始终只读。
