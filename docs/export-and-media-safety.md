# 导出与媒体安全边界

## 1. 目标

明确文件提取、报告导出、媒体预览三条链路的安全边界，避免：

- 静默覆盖
- 路径越界
- 宿主真实路径泄露
- 可推导、长期有效的媒体访问标识

V2 安全治理与发布门禁总计划见：

- `docs/design-constraints.md`
- `docs/documentation-index.md`

## 2. 文件提取

当前实现：

- `ExtractFileRequest.overwrite` 默认 `false`
- 目标为目录时直接拒绝
- 目标已存在且未显式允许覆盖时返回冲突
- 父目录按需创建
- 写入走临时文件再 rename 的原子流程
- 提取动作写入审计日志

要求：

- 先校验路径，再写入
- 错误返回统一走脱敏 `CommandError`
- 不记录完整宿主绝对路径到审计日志

## 3. 报告导出

当前实现：

- `ExportReportRequest.scope` 选择操作系统、物理设备、浏览器与邮件摘要
- 输出目录由 case workspace 下的 `reports/` 承接
- 生成文件使用同目录临时文件，完成同步后通过 `persist_noclobber` 发布
- 生成记录保存文件大小与 SHA-256，历史状态包含 running、completed、failed、cancelled
- `SaveReportRequest` 使用当前案件内的报告标识，保存操作校验文件大小与 SHA-256
- `SaveReportRequest.overwrite` 默认 `false`，原生保存对话框确认目标后可显式提交 `overwrite=true`

要求：

- 默认拒绝覆盖
- 导出失败必须清理临时文件
- 错误信息不得把内部路径、SQL、堆栈直接暴露到前端

## 4. 媒体预览

当前实现：

- 小文件可 inline data URL
- 大文件走 protocol / range
- 协议 URL 不直接暴露宿主真实路径
- 媒体 handle 使用 PreviewRuntimeRegistry 管理的临时 token
- handle 与当前 case 绑定，并带 TTL
- case close / delete 后对应 handle 失效

要求：

- 媒体 handle 不能再用可推导的 `file:<id>` 形式对外暴露
- protocol 错误信息统一脱敏
- 前端仅把 handle 当作短期、受限凭据使用

## 5. overwrite 口径

PNG carving 的预览与导出只接受案件内 source-scoped Artifact ID；来源 revision、
logicalDisk 视图及原始 offset/length 必须仍有效。预览每次至多 1 MiB，经 evidence
reader 读取；前端 Hex 预览请求 64 KiB，不把宿主证据路径转成媒体 URL。
导出以 64 KiB buffer 复算整个候选的 SHA256，写同目录临时文件，sync 后使用
no-clobber 原子发布；该接口没有 overwrite 选项。失败时移除临时文件。

- 默认拒绝覆盖
- 如前端提供“覆盖”选项，必须是显式用户操作
- 文档、测试和验收都必须覆盖“默认不覆盖”的真实行为

## 6. 最低测试要求

- 文件提取到已存在文件时返回冲突
- 报告导出默认不覆盖
- 导出与提取都使用原子写入
- 媒体协议与 range 响应不泄露宿主路径
- 大媒体文件使用短期 handle，不暴露 `file:<id>`

## 7. V2 补充要求

- 导出、提取、媒体 handle 结果必须能进入统一审计记录
- overwrite 行为必须进入候选发布回归
- 媒体协议、导出策略与错误脱敏必须纳入 release scorecard
- 治理服务使用的 security defaults 与 error taxonomy 仓库事实源为 `testdata/governance/v2-security-taxonomy.json`
