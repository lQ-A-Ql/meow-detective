# Windows 桌面构建

在仓库根目录使用 Visual Studio 2022 的 x64 开发环境。前端资源按现有桌面构建流程生成。

| 功能 | Cargo 命令 |
| --- | --- |
| Full，默认启用全部扩展 | `cargo build --locked -p forensics-desktop` |
| Core，禁用四项扩展 | `cargo build --locked -p forensics-desktop --no-default-features` |
| Core 加 Android 镜像读取和分析 | `cargo build --locked -p forensics-desktop --no-default-features --features android` |
| 仅增加逻辑和物理挂载 | `cargo build --locked -p forensics-desktop --no-default-features --features mount` |
| 仅增加仿真 | `cargo build --locked -p forensics-desktop --no-default-features --features emulation` |
| 仅增加 MCP | `cargo build --locked -p forensics-desktop --no-default-features --features mcp` |

多个扩展使用逗号连接。`full` 启用 `mount,emulation,mcp,android`。构建单个桌面版本时只选择桌面包，工作区构建会合并多个成员请求的依赖特性。

Core 支持案件管理、Windows 和 Linux 镜像导入、分析、检索、预览、导出、案件概览与统计。原始证据只读，案件数据库和导出目录仍可写。未启用 Android 时仍识别稀疏镜像签名，拒绝将这类输入当作 RAW 导入。此前使用含 Android 的精简构建时，请显式指定 `--features android`。

Core 不启动 MCP 监听，也不执行等待分派的 MCP 任务。使用包含 MCP 的版本重新打开案件可继续处理这些任务。

所有版本保留桌面命令名称。调用当前版本未包含的扩展会返回 `UNSUPPORTED`。`scripts/check-desktop-features.ps1` 检查 Windows 生产依赖，排除测试依赖对结果的影响。
