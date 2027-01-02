# MCP 安全模型

## 服务边界

应用通过内置 Rust `rmcp` 服务向外部调查客户端提供取证能力。Streamable HTTP 地址为 `http://127.0.0.1:3001/mcp`，桌面启动时初始化，退出时停止。设置页面管理服务启停、地址复制、工具发现、逐项开关和工具调试。

应用配置目录中的 `mcp-host.json` 使用 `meow.mcp.v1.HostSettings` 的 ProtoJSON 表示，独立保存 `enabled`、`disabledTools` 和 `policyVersion`。默认启用服务，工具默认全部允许；设置页面可以通过 `disabledTools` 单独关闭工具。配置文件不存在时使用默认值；已存在文件要求 `enabled` 为布尔值，读取失败、格式无效、未知字段或超过 32 KiB 时停止服务。保存显式保留 `enabled` 和 `disabledTools`，采用同目录中间文件、同步写入与原子替换。

当前生产代码包括四个桌面命令：`get_mcp_host_status`、`set_mcp_host_settings`、`list_mcp_host_tools`、`call_mcp_host_tool`。桌面入口使用 Tauri Raw IPC 传输 Protobuf；Schema 位于 `proto/meow/mcp/v1/management.proto`，业务转换位于 `crates/transport/src/mcp_management.rs`，前端入口位于 `frontend/src/lib/api/mcp-host.ts`。工具参数和动态结果使用 `AttributeValue`，运行指标使用独立 `HostMetrics` 分支，错误使用 `RpcError`。HTTP 保持标准 MCP JSON-RPC，与桌面调试共享目录、工具开关检查和执行器。

## 客户端信任策略

服务信任所有已经连接的客户端，客户端无需提供凭据。设置页面管理本机 MCP 服务开关和工具开关。

MCP 服务监听本机回环地址，每次请求绑定当前案件会话。所有客户端均可发现完整工具目录，访问当前案件的数据源、证据内容和任务。HTTP Host、Origin 和 Authorization 请求头不参与访问判定；未打开案件时拒绝请求。

本机客户端默认读取全部案件数据源和证据内容。外部 `extract_file` 请求使用完整 `fileRef` 和可选相对 `relativePath`；服务端写入当前案件的 `exports/mcp/<dataSourceId>` 目录，拒绝主机绝对路径、父目录跳转、设备路径和符号链接越界，默认 `overwrite=false`，并在创建目录前检查注册证据源保护范围。案件会话切换后，新的请求使用新的当前案件；既有文件句柄保持案件与来源绑定，不能跨案件复用。

## 工具目录

工具目录由 `crates/mcp-adapter/src/catalog.rs` 统一提供，按查询、后台任务和文件提取分类。

| 功能 | 工具名称，省略 `forensics.` |
|---|---|
| 案件与数据源 | `get_current_case`、`list_data_sources`、`get_data_source`、`list_jobs`、`get_job`、`get_task`、`cancel_job`、`start_content_index`、`list_report_templates`、`get_report_history`、`start_report_export`、`get_mcp_metrics` |
| 文件目录与内容 | `list_files`、`get_file_metadata`、`analyze_image_steg`、`read_file`、`close_file`、`extract_file` |
| Registry 会话 | `browse_registry_key`、`open_registry_hive`、`resolve_registry_key`、`list_registry_subkeys`、`list_registry_values`、`read_registry_value_range`、`close_registry_hive` |
| 文件分类 | `get_evidence_classification_summary`、`get_file_classification_board` |
| Windows 分析 | `get_analysis_system_info`、`get_registry_summary`、`get_registry_structured_summary`、`get_browser_history_summary`、`get_email_summary`、`get_event_log_events`、`get_analysis_report` |
| Linux 分析 | `get_linux_artifact_summary`、`list_linux_services`、`list_docker_containers`、`list_docker_images` |
| Android 分析 | `get_android_device_info`、`get_android_package_summary` |
| 插件结果 | `list_plugin_modules`、`get_plugin_module`、`get_plugin_family_entries` |
| 案件聚合 | `get_case_overview`、`get_correlation_snapshot`、`query_graph`、`get_provenance_chain` |
| 时间线 | `get_timeline_events`、`get_timeline_event`、`get_timeline_facets` |
| 搜索与索引 | `search_files`、`get_content_index_coverage` |

桌面和 HTTP 工具发现均返回完整目录。业务目录使用 `ToolAccess::Read/Write` 标记操作类型，HTTP 将其映射为 `readOnlyHint` 和 `destructiveHint`，桌面消息使用 `readOnly` 和 `destructive`。`cancel_job`、`start_content_index`、`start_report_export` 与 `extract_file` 的只读标记为 `false`、写入提示为 `true`。工具提示属于元数据，工具开关由后端检查。

Linux 服务和 Docker 信息通过专用分页工具返回：`list_linux_services`、`list_docker_containers` 和 `list_docker_images`。它们描述证据中的配置和状态记录，并返回可继续读取的 source-scoped 文件标识。服务与容器的实际控制操作未进入目录。

## 案件和证据访问

请求入队前记录案件 ID 和会话 ID；取得执行许可后再次验证，查询和审计使用同一份案件上下文。排队期间切换案件会使请求失效。目录结果提供显示用的全局文件 ID 和完整 `EvidenceRef`；证据打开与提取验证引用中的案件、来源修订、目录代次和文件归属。目录遍历与证据读取复用应用服务、源数据库及证据读取器。

查询连接以 SQLite 只读模式打开。原始证据、源数据库保持只读；案件数据库接收审计记录。文件提取另行通过案件写入连接记录提取过程。摘要清理主机源路径、内部存储路径、凭据及原始插件诊断；文件内容工具按请求返回证据字节。

| 边界 | 当前限制 |
|---|---|
| 监听地址 | `127.0.0.1:3001` |
| 请求大小 | HTTP 最多 64 KiB；桌面 Raw Protobuf 最多 1 MiB |
| 并行执行 | 两个调用；等待总数最多 16 个，HTTP 与桌面共用容量 |
| 等待时间 | 最多五秒；容量不足立即拒绝 |
| 执行截止时间 | 普通查询 30 秒，文件读取 60 秒，超时触发协作取消 |
| 拒绝事件审计 | 两个写入许可、16 个等待许可，等待最多一秒；容量不足返回 `MCP_AUDIT_BUSY` 并记录应用审计 |
| 工具数据 | 业务数据 JSON 最多 1 MiB，流式计数检查；协议封装另计 |
| 文件目录 | 默认每页 100 条，最多 200 条 |
| 文件读取 | 每块最多 64 KiB |
| 时间线条目分页 | offset 最大 10000；继续分页使用返回的 nextCursor 作为 cursor，并将 offset 设为 0 |
| 关联快照 | 每类默认 50 条，最多 100 条，提供继续读取信息 |

查询接口不接收任意 SQL、桌面命令名称或主机文件读取路径。平台能力不足时返回错误。

## 文件内容与提取

调用 `list_data_sources` 获取数据源 ID，然后通过 `list_files` 获取目录、文件和 `evidenceRef`。目录 ID 作为 `parentId` 继续浏览。首次 `read_file` 请求携带 `fileRef`；后续请求使用返回的 `handleId`，两个目标字段互斥。首次打开可携带 `expectedSessionBinding`，续读使用已建立的会话。请求同时提供字节 `offset`、有界 `length` 和 `FileEncoding` 枚举。

文件消息的唯一 Schema 为 `proto/meow/mcp/v1/files.proto`，HTTP 通过 `crates/transport/src/proto_json.rs` 映射。`offset/size/nextOffset` 及来源修订中的 `uint64` 输出十进制字符串；`data`、`chunkSha256` 和绑定中的字节字段输出 Base64。`encoding` 使用 ProtoJSON 枚举名称，例如 `FILE_ENCODING_AUTO`。

读取结果包括 `handleId`、`sourceRevision`、`size`、`offset`、`nextOffset`、`bytesRead`、`eof` 和 `chunkSha256`；首次响应另携带 `binding`。内容通过 `text/data` 互斥分支返回；自动编码对有效且不含 NUL 的 UTF-8 块返回 `text`，其余内容返回 `data`。显式 UTF-8 编码遇到无效 UTF-8 返回错误。客户端按字节续读，块哈希验证当前块，来源绑定和读取会话验证跨块身份。

内容读取复用预览读取器和已验证的 BitLocker 运行状态。`eof=true` 后客户端调用 `close_file` 释放句柄；首次读取或当前调用失败时释放新建会话。既有会话继续执行来源验证，并受案件、来源和缓存生命周期约束。NTFS WOF 支持 XPRESS 4K/8K/16K 与 LZX 32K 的范围读取；外置 WIM 提供器返回不支持。

桌面调试中的 `extract_file` 需要工具已启用，将当前案件普通文件写入明确的外部绝对路径。路径必须位于案件工作区与注册证据源目录之外。默认 `overwrite=false`；验证目标存在性、符号链接、Windows ADS 和设备路径，记录输出大小与 SHA-256。原始证据始终只读。

执行器连接 SDK 取消信号、截止时间和服务停止信号。案件 SQL 连接安装进度检查和中断处理。源数据库和案件关系数据库的统一只读连接工厂接入当前读取作用域，SQL 执行与锁等待都检查取消状态。作用域属于执行线程，结束时恢复前一个作用域；连接回调读取当前作用域，复用连接不会保留旧请求的取消状态。

同步证据读取正在执行时，取消状态在读取结束后检查；实际执行结束前持续持有并行许可。底层证据 I/O 的全程协作取消仍需继续接入。

桌面工具调用通过 `HostToolCallResult.outcome` 区分动态业务结果、运行指标和 `RpcError`；前端将失败结果映射为文本 `error` 与完整 `errorDetails`，保留错误码、分类、恢复标记、建议和安全详情。命令解码失败使用外层响应的错误分支。HTTP 工具失败声明 `isError=true`，在文本内容和 `structuredContent.error` 中返回相同错误信息。取消与执行超时分别使用 `cancelled`、`timeout` 分类。动态整数通过 `AttributeValue` 保留完整范围，前端任务结果按对应 ProtoJSON Schema 恢复具体类型。

## 审计

案件执行阶段会记录工具名称和成功状态，文件提取另写提取审计。审计不保存工具参数、令牌、凭据或结果正文。数据库中的既有审计记录使用字符串读取，能够继续读取历史操作名称。

HTTP 审计调用者为 `http`，桌面调用者为 `desktop`。工具执行、未知工具拒绝、排队容量不足、排队超时和取消均记录审计；记录包括请求 ID、入口、结果和错误码。未知工具名仅记录为 `unknown`，参数与响应正文不进入审计。

案件会话仍匹配时，事件写入案件审计；案件未打开、会话已失效或协议拒绝等事件记录应用审计日志。执行阶段持续持有案件访问许可直至案件审计完成。案件审计写入失败会使调用返回失败。拒绝事件使用独立的有限审计容量，容量不足会返回可重试错误并记录应用审计日志。

工具调用、资源访问、Prompt 访问和任务操作写入案件审计；请求头和证据正文不进入审计。

## 当前能力限制

| 项目 | 当前行为 |
|---|---|
| 客户端访问 | 信任所有连接客户端，通过当前案件会话和工具开关确定可执行操作 |
| 案件范围 | 查询、文件读取和任务访问限定在当前案件；协议任务绑定创建时的案件会话 |
| 批量开关 | 仅修改查询工具，保留写入工具的独立状态 |
| 请求取消 | 队列、案件 SQL、源数据库 SQL 与锁等待接入取消；底层证据 I/O 待继续接入 |
| 队列容量 | 两个执行、16 个等待，HTTP 与桌面共用容量 |
| 输出定义 | 文件、搜索、时间线、报告、Job 状态和指标消息复用生成的字段级输出 Schema；Registry 输入复用生成 Schema，其他动态结果由工具目录发布输出定义 |
| 协议资源 | 已声明 Tools、Resources、ResourceTemplates、Prompts 与 Tasks；提供案件概览资源和三类 Prompt |
| 长任务 | `list_jobs`、`get_job`、`get_task` 和 `cancel_job` 已暴露现有任务状态、结果与取消请求；内容索引、分析和报告导出任务均复用案件任务表；rmcp Tasks 与 `get_mcp_metrics` 已接入长任务管理 |

## 验证入口

- `apps/desktop/src-tauri/tests/unit/mcp_host/`：真实 HTTP 初始化、工具发现、内容读取、任务操作、导出目录、案件切换、客户端信任策略和设置持久化。
- `crates/mcp-adapter/tests/mcp_host_files.rs`、`crates/mcp-adapter/tests/mcp_host_queries.rs`：应用服务读取、查询边界及结果。
- `crates/transport/tests/mcp_management_protocol.rs`：管理消息、参数存在性、完整整数、指标分支和工具错误分支。
- `crates/transport/tests/mcp_proto_json.rs`：文件消息的 ProtoJSON 映射、范围位置、字节内容、摘要与来源绑定。
- `frontend/tests/lib/api/mcp-management-protobuf.test.ts`、`mcp-job-protobuf.test.ts`：真实二进制往返、整数、可选字段、任务结果和错误信息。
- `frontend/tests/features/mcp/components/`：本机服务和工具操作界面。
- `scripts/check-proto-generated.ps1`：生成类型、描述符和 Schema 的一致性。

私有 E01 内容测试位于 `crates/mcp-adapter/tests/mcp_host_real_file.rs`，默认忽略，需显式提供 `FORENSICS_MCP_CASE_ROOT`、`FORENSICS_MCP_FILE_ID` 和 `FORENSICS_MCP_EXPECTED_PREFIX_HEX`。WOF 校验还需要 `FORENSICS_MCP_WOF_FILE_ID` 与独立来源的 `FORENSICS_MCP_WOF_EXPECTED_SHA256`。
