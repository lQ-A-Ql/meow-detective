<div align="center">

# Meow~Detective

![Meow~Detective banner|697](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/ChatGPT%20Image%202026%E5%B9%B47%E6%9C%8829%E6%97%A5%2016_08_08.png)

**面向磁盘镜像、逻辑目录、Android 镜像与 Linux/PVE 证据源的本地离线数字取证工作台**

Rust 后端 · Tauri 2 桌面应用 · React 18 调查界面

[功能亮点](#功能亮点) · [界面展示](#界面展示) · [功能详解](#功能详解) · [快速开始](#快速开始) · [文档](#文档)

</div>

---

## 简介

Meow~Detective 把证据接入、文件浏览、制品提取、全文检索、时间线与关联分析整合在同一个桌面工作台中。所有处理在本机离线完成，原始证据全程只读，调查员可以从镜像导入一路走到报告导出。

后端由 59 Rust crates 组成（另有桌面应用，共 60 个成员），覆盖 12 frontend pages、157 Tauri commands、33 source modules、migration scripts (111)、206 test files。上述计数由 `scripts/check-doc-drift.ps1` 与仓库结构同步校验。

## 功能亮点

| | |
|---|---|
| **多格式证据接入** | E01/EWF、RAW/dd/img、ISO9660/Joliet、VHD/VHDX、QCOW/QCOW2、flat VMDK、Android sparse、逻辑目录、tar/gzip 逻辑包、Linux 集群目录与 Windows 物理磁盘 |
| **深度文件浏览** | MBR/GPT 自动识别，NTFS、FAT、exFAT、ext4、XFS、Btrfs、F2FS、EROFS 与 LVM，多格式预览与按需提取 |
| **Windows 取证** | 注册表、EVTX、Prefetch、LNK、Jump List、Shellbags、浏览器、USB、邮件与 BitLocker |
| **Linux / PVE 取证** | journal、shell 历史、包管理、cron、Web/数据库服务、Docker、MD RAID、PVE/Ceph |
| **Android 分析** | 设备属性、SettingsProvider、包信息与 APK 标签/图标 |
| **仿真取证** | COW overlay 直通 VMware 虚拟机，原始证据保持只读 |
| **调查与关联** | 全文检索、时间线、实体归并与关联图，HTML/CSV/JSON/证据包报告 |
| **MCP 接入** | 内置本机 MCP 服务，51 个工具供外部智能体查询案件 |

## 界面展示

|                          案件导入页                          |                          镜像导入页                          |
| :----------------------------------------------------------: | :----------------------------------------------------------: |
| ![image-20261021220435665](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/image-20261021220435665.png) | ![image-20261021220512877](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/image-20261021220512877.png) |
|                        **文件树预览**                        |                        **数据源分析**                        |
| ![image-20261021220611664](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/image-20261021220611664.png) | ![image-20261021220943464](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/image-20261021220943464.png) |
|                           **搜索**                           |                         **TIMELINE**                         |
| ![image-20261021221114880](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/image-20261021221114880.png) | ![image-20261021221153786](https://raw.githubusercontent.com/lQ-A-Ql/blog-image/main/image-20261021221153786.png) |

## 功能详解

### 证据接入与文件浏览

- **数据源**：E01/EWF、单文件 RAW/dd/img、VHD（fixed/dynamic/differencing）、VHDX、QCOW/QCOW2（含 backing chain）、monolithic-flat VMDK、ISO9660/Joliet、Android sparse、逻辑目录、tar/gzip 逻辑包、Linux 集群目录；Windows 主机物理磁盘通过 `\\.\PhysicalDriveN` 只读导入。ISO9660/Joliet 与 flat VMDK 同样可作为镜像内嵌套卷解析。
- **统一只读 reader**：各类容器先进入统一的只读 reader，再进行分区探测与文件系统解析，按 magic/footer 识别格式，不依赖扩展名。
- **分区与文件系统**：自动识别 MBR/GPT；支持 NTFS、FAT、exFAT、ext4、XFS、Btrfs、F2FS、EROFS 以及 Linux LVM 逻辑卷映射。
- **高性能导入**：NTFS 按资源预算并行读取并解析 MFT；文件目录、制品、时间线与搜索索引分阶段发布，目录可浏览后即可开始调查，其余分析阶段持续推进并显示进度。
- **文件浏览**：目录分页、筛选、自然排序与属性查看；文本（含语法高亮）、Hex（流式全文搜索与区间高亮）、图片、音视频、PDF/Office/SQLite 预览均采用范围读取，大文件即开即看。
- **提取与恢复**：向指定路径提取文件并返回进度与完整性信息；NTFS、ext4、XFS 支持删除文件恢复与雕刻；NTFS WOF 压缩（XPRESS 4K/8K/16K、LZX 32K）按需解压。
- **镜像挂载**：逻辑分区通过 Dokan 发布为资源管理器可见的只读盘符；整盘模式通过本机回环 iSCSI 交由 Windows 原生卷管理。
- **Linux MD RAID**：读取成员盘阵列元数据并组装目录，支持跨 VG 组装与不等尺寸 RAID0 zone，可取消。

### Windows 取证

- **注册表**：SYSTEM、SOFTWARE、NTUSER、SAM、SECURITY、USRCLASS、Amcache，含 LOG1/LOG2 日志恢复。
- **事件日志**：EVTX 解析，开关机、登录、进程、账户与应用事件分类。
- **用户行为**：Prefetch、LNK、Jump List、Recycle Bin、SRU、Thumbcache、Shellbags、MuiCache、浏览器历史/下载/会话。
- **外设与邮件**：USB 存储历史关联卷标与盘符；Foxmail 邮箱与账号并入邮件分析；PST/OST/mbox 容器读取。
- **浏览器与凭据**：Chrome、Edge、Firefox 数据提取与离线 DPAPI 链路。
- **BitLocker**：卷元数据检查，密码/恢复密码解锁，本地 UTF-8 密码字典逐行验证（可取消，显示进度）；匹配的 Windows x64 内存镜像可用于密钥恢复与卷级验证，内嵌 1077 个 build 的内核符号注册表（Windows 10 10240 → Windows 11 28000）。

### Linux 与 PVE 取证

- **系统与服务**：systemd journal、wtmp、bash history、apt/dpkg/yum/dnf、cron、sudo/auth.log、系统配置、Git/GitLab、Nginx/Apache、MySQL/MariaDB。
- **容器**：systemd 服务状态、Docker 容器与镜像元数据，按数据源隔离展示。
- **独立分析视图**：Linux 数据源自动进入专属视图，与 Windows 分析互不干扰。
- **PVE / Ceph**：成员发现、宿主 LVM/ext4、BlueStore/BlueFS/RocksDB 元数据读取、RBD 派生虚拟磁盘与文件预览。

### Android 分析

- Android sparse 镜像展开为逻辑镜像，镜像内 ext4/F2FS/EROFS 文件系统可浏览、预览与提取。
- 设备信息：`build.prop`（型号、厂商、版本、指纹、序列号）、SettingsProvider（Android ID、设备名）。
- 应用信息：`packages.xml`/`packages.list`（包名、版本、安装/更新时间、安装器、UID）、每用户的安装/停用/挂起/隐藏/停止状态，以及按需读取 APK 标签与 PNG/WebP 图标。

### 仿真取证

- **COW 直通**：E01、单文件 RAW/dd/img 与 flat VMDK 通过写时复制 overlay 直接启动，guest 写入只落入单次会话的 overlay，原始证据保持只读。
- **VMware 一键启动**：自动生成 VMDK 描述文件与 VMX 配置，通过 `vmrun` 启动、软关机与释放会话。
- **启动预检**：复用导入阶段的全局索引，Windows 检查注册表配置单元与启动风险，Linux 识别发行版、根文件系统与 LVM 布局并给出启动路线建议。
- **登录绕密**：维护引导 ISO 由应用内生成；Windows 支持 SAM 与 Utilman 绕密，Linux 支持 `/etc/shadow` 编辑，并提供 GRUB 引导参数手册路线。
- **虚拟机配置**：CPU（1–64 核）、内存（512–65536 MiB）、网络模式（off/host-only/NAT/bridged）、剪贴板与时间同步均可在界面中选择。

### 调查、关联与输出

- **检索与时间线**：全文检索、统一时间线、实体归并与关联图；案件概览展示跨源关联统计。
- **制品分页**：基于快照游标的跨源有序分页，数据变化时游标自动失效，保证列表视图一致。
- **报告**：HTML、CSV、JSON 与证据包导出，内容自动脱敏。
- **MCP 服务**：监听 `http://127.0.0.1:3001/mcp`，设置页管理启停与工具开关；提供 51 个工具，覆盖案件、数据源、文件与注册表浏览、分析摘要、Linux services/Docker、时间线、搜索、图查询与溯源、任务管理及报告导出；支持 tools/resources/prompts/tasks，所有调用绑定当前案件并记录审计。

## 支持范围

| 领域 | 覆盖内容 |
|---|---|
| Windows | 核心能力：文件系统、注册表、事件日志、用户行为、浏览器、邮件、BitLocker |
| Linux | 核心能力：ext4/XFS/Btrfs/LVM/MD RAID，系统日志、服务、Web/数据库、Docker |
| Android | sparse 镜像、ext4/F2FS/EROFS 文件系统、设备与应用元数据 |
| 镜像与虚拟磁盘 | E01、RAW/dd/img、ISO9660/Joliet、VHD、VHDX、QCOW/QCOW2、monolithic-flat VMDK、Android sparse |
| PVE / Ceph | 成员发现、BlueStore/RBD 解析与派生虚拟机文件树，持续扩展中 |
| 仿真取证 | VMware Workstation 后端，Windows 与 Linux 镜像 |

各解析器的成熟度与样本基线见 [解析器支持矩阵](docs/parser-support-matrix.md) 与 [格式覆盖补充说明](docs/known-unsupported-formats.md)。

## 架构概览

```mermaid
flowchart TB
    UI["React 18 + TypeScript + Vite<br/>调查工作台"]
    IPC["Tauri 2 IPC<br/>commands / events"]
    CMD["桌面命令层<br/>校验、协议适配"]
    SVC["应用服务层<br/>案件、导入、预览、分析、导出编排"]
    CORE["核心能力层<br/>证据读取、文件系统、制品、检索、时间线、报告"]
    STORE["持久化与运行时<br/>SQLite 控制面、Fjall 明细投影、索引、密钥存储"]
    EVIDENCE["只读证据源<br/>E01 / RAW / VHD / VHDX / QCOW2 / Android sparse / 目录 / 逻辑包 / 集群成员"]

    UI --> IPC --> CMD --> SVC
    SVC --> CORE
    SVC --> STORE
    CORE --> EVIDENCE
    STORE --> EVIDENCE
    IPC -. "进度与状态事件" .-> UI
```

- **案件级数据库**（`app.db`）管理案件、数据源注册、任务与审计；每个数据源的 `source.db` 保存控制信息、处理阶段与发布回执。
- **数据源明细**（分区、文件树、制品、时间线、搜索）以 Fjall 原子 generation 持久化，读取固定在已发布 generation 上，视图始终一致。
- **跨源关联**投影保存于 `indexes/case-graph.db`，可随时重建。
- **导入与恢复**：每个数据源按 Catalog → Graph → Platform → Artifacts → Timeline → Search 分阶段处理并记录回执，启动时自动恢复收敛。

## 快速开始

### 运行环境

| 项目 | 要求 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 权限 | 发布版以管理员身份运行（启动时 UAC 授权） |
| 逻辑分区挂载 | 安装 [Dokan](https://github.com/dokan-dev/dokany) runtime |
| 物理磁盘挂载 | Microsoft iSCSI Initiator（`MSiSCSI`）；挂载期间自动按需启动，租约结束后恢复启动类型 |
| 仿真取证 | VMware Workstation（含 `vmrun`） |
| 前端 | WebView2 Runtime |

### 开发环境

- Rust `1.99.0`（由 `rust-toolchain.toml` 固定）
- Node.js LTS、Corepack、pnpm `10.25.0`
- Visual Studio 2022 Build Tools（Desktop development with C++ 与 Windows SDK）
- Python 3.11+（仅用于便携版发布脚本）

涉及链接的 Rust 命令请在 **x64 Native Tools Command Prompt for VS 2022** 或已执行 `vcvars64.bat` 的终端中运行。

### 构建与运行

```powershell
# 安装依赖
corepack enable
pnpm --dir frontend install --frozen-lockfile
cargo fetch

# 构建前端并启动桌面应用
pnpm --dir frontend build
Set-Location apps/desktop/src-tauri
cargo tauri dev
```

UI 走查可使用 `pnpm --dir frontend dev:mock`（Mock IPC，仅 dev server）。

### 质量检查

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p containers-bolt --bin meow-bolt-worker
$env:FORENSICS_BOLT_READER_EXE = (Resolve-Path target/debug/meow-bolt-worker.exe).Path
cargo test --workspace

pnpm --dir frontend typecheck
pnpm --dir frontend lint
pnpm --dir frontend test
```

### 发布与更新

```powershell
pnpm --dir frontend build
Set-Location apps/desktop/src-tauri
cargo build --release
```

发布产物为**签名便携 EXE**，由 `scripts/portable-release.py` 完成 `preflight` → `package` → 签名 → `manifest`。应用内置更新检查与自更新（`crates/portable-updater`）：更新索引经 minisign 签名校验，下载来源限定为 GitHub release，替换由独立 helper 执行，先备份、验证启动、失败即回滚。

## 工程结构

| 路径 | 职责 |
|---|---|
| `frontend/` | React 18、TypeScript、Vite、Tailwind 4 调查界面 |
| `apps/desktop/src-tauri/` | Tauri shell、命令适配与事件桥接 |
| `proto/meow/` | 跨边界消息 Schema，生成 Rust / TypeScript 代码 |
| `crates/app-services/` | 应用用例编排 |
| `crates/evidence-mount/`、`mount-services/`、`dokan-adapter/`、`physical-mount/` | 只读镜像挂载：逻辑分区（Dokan）与整盘（loopback iSCSI） |
| `crates/evidence-core/`、`image-e01/`、`fs-*/` | 证据 reader、E01、分区探测与文件系统 |
| `crates/artifacts-windows/`、`artifacts-linux/`、`artifacts-android/`、`artifacts-browser/` | 平台制品解析 |
| `crates/volume-bitlocker/`、`bitlocker-dictionary/`、`memory-windows/` | BitLocker 解密、并行/OpenCL 字典 KDF 与 Windows 内存镜像原语 |
| `crates/search/`、`timeline/`、`reports/` | 检索、时间线、报告 |
| `crates/mcp-adapter/` | 本机 MCP 适配层 |
| `crates/persistence-source/`、`persistence-sqlite/`、`persistence-fjall/` | 数据源与案件存储 |
| `crates/evidence-emulation/`、`emulation-services/`、`winpe-maintenance/` | 仿真取证 |
| `crates/ceph-reconstruction/`、`ceph-wire/`、`rocksdb-wire/` | Ceph / BlueStore / RocksDB 解析 |
| `docs/`、`scripts/` | 文档、质量门禁与回归脚本 |

## 文档

- [文档索引](docs/documentation-index.md)
- [解析器支持矩阵](docs/parser-support-matrix.md)
- [格式覆盖补充说明](docs/known-unsupported-formats.md)
- [预期 JSON 规范](docs/expected-json-contract.md)
- [错误分类手册](docs/error-classification-manual.md)
- [错误分类与脱敏口径](docs/error-taxonomy.md)
- [性能基线](docs/benchmark-baseline.md)
- [验证可信框架](docs/validation-trust-framework.md)
- [插件开发规范](docs/plugin-development-contract.md)
- [MCP 安全模型](docs/mcp-security-model.md)
- [导出与媒体安全](docs/export-and-media-safety.md)

性能门禁的结构化事实源为 `testdata/governance/v2-benchmark-baseline.json`。

## 许可证

本项目采用 [MIT License](LICENSE)。

## 致谢与第三方声明

感谢以下开源项目为 Meow~Detective 提供的设计参考与基础能力。各项目许可证归其作者所有，具体来源与许可证文本见对应 crate 的 `NOTICE` / `LICENSE` 文件及 `vendor/` 下的说明。

| 项目 | 许可证 | 用途 |
|---|---|---|
| [Autopsy](https://github.com/sleuthkit/autopsy) | Apache-2.0 | 取证工作台能力分层与工作流设计参考 |
| [The Sleuth Kit](https://github.com/sleuthkit/sleuthkit) | IPL-1.0 / CPL-1.0 | BitLocker 处理顺序与元数据冗余策略参照 |
| [Dokany](https://github.com/dokan-dev/dokany) / [dokan-rust](https://github.com/dokan-dev/dokan-rust) | LGPL / MIT | 逻辑分区只读盘符的用户态文件系统 runtime 与 Rust 绑定（Dokan runtime 由用户安装） |
| [libewf](https://github.com/libyal/libewf) | LGPL-3.0 | E01 句柄生命周期与挂载回调设计参考 |
| [Microsoft go-winio](https://github.com/microsoft/go-winio) | MIT | NTFS WOF WIM-LZX 解压算法适配（许可证见 `crates/fs-ntfs/NOTICE`） |
| [libyal/libfwevt](https://github.com/libyal/libfwevt) | LGPL-3.0 | EVTX `WEVT_TEMPLATE` manifest 解析的格式参考 |
| [AOSP libsparse / liblp](https://android.googlesource.com/platform/system/core/+/refs/heads/main/libsparse/) | Apache-2.0 | Android sparse / 逻辑分区格式参照 |
| [XFS 内核日志格式](https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/tree/fs/xfs) / [xfsprogs](https://git.kernel.org/pub/scm/fs/xfs/xfsprogs-dev.git) | GPL-2.0 | XFS 日志解析的格式参照 |
| [Linux 内核 ext4/jbd2](https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/tree/fs/ext4) | GPL-2.0 | ext4 日志重放语义参照 |
| [systemd](https://github.com/systemd/systemd) | LGPL-2.1+ | journal 字段哈希算法（Jenkins lookup3、SipHash-2-4）移植 |
| [iscsi-target](https://github.com/lawless-m/iscsi-crate) | MIT OR Apache-2.0 | 物理磁盘模式的本机 loopback iSCSI target（`vendor/iscsi-target`，补丁说明见 `MEOW_PATCH.md`） |
| [Microsoft Windows iSCSI API](https://learn.microsoft.com/windows/win32/iscsi/portal) | Microsoft Learn / Windows SDK 条款 | 通过系统 iSCSI Initiator 与服务控制管理器 API 完成物理挂载 |
| [omerbenamram/EVTX](https://github.com/omerbenamram/EVTX) | MIT OR Apache-2.0 | `crates/evtx-patched` 的上游，含公共测试样本 |
| [SecurityRonin/bitlocker-forensic](https://github.com/SecurityRonin/bitlocker-forensic) / [elephant-diffuser](https://github.com/SecurityRonin/elephant-diffuser) | Apache-2.0 | `crates/volume-bitlocker` 的派生基础（见 `NOTICE` 与 `docs/bitlocker-dependency-decision.md`） |
| [shadcn/ui](https://ui.shadcn.com/) | MIT | 前端 UI 原语组件（见 `frontend/ATTRIBUTIONS.md`） |
| [winbindex](https://github.com/m417z/winbindex) | GPL-3.0 | ntoskrnl build 元数据索引，用于内嵌内核符号注册表采集 |
| [fjall](https://github.com/fjall-rs/fjall) | MIT OR Apache-2.0 | LSM 键值存储（`vendor/fjall-3.1.13`，补丁见 `LOCAL-PATCH.md`） |
| [sysinfo](https://github.com/GuillaumeGomez/sysinfo) | MIT | 来源任务的进程身份检查（见 `crates/source-kernel/THIRD-PARTY-NOTICES`） |
| [tinybmp](https://docs.rs/tinybmp/0.7.0/tinybmp/) | MIT OR Apache-2.0（选择 MIT） | 图像检查的 BMP 读取基础（见 `vendor/tinybmp-0.7.0/LOCAL-PATCH.md`） |
| [bbolt-rs](https://github.com/ambaxter/bbolt-rs) | MIT | Bolt 页解码基础（见 `vendor/bbolt-rs/PLATFORM.md`） |
| [tar](https://github.com/alexcrichton/tar-rs) | MIT OR Apache-2.0 | tar 逻辑包读取（`vendor/tar-0.4.46`，补丁见 `MEOW-PATCH.md`） |
| [image-gif](https://github.com/image-rs/image-gif) / [image-webp](https://github.com/image-rs/image-webp) / [jpeg-decoder](https://github.com/image-rs/jpeg-decoder) / [ico](https://github.com/mdsteele/rust-ico) / [kamadak-exif](https://github.com/kamadak/exif-rs) | MIT / Apache-2.0 / BSD-2-Clause | 图像预览与检查的格式解码（`vendor/` 下各目录的 `LOCAL-PATCH.md` 记录改动与上游版本） |
| [Skia](https://github.com/google/skia) `jpeg_segment_scan` | BSD-3-Clause | JPEG 段扫描（`vendor/skia-jpeg-scanner`，源码未改动，见 `UPSTREAM.md`） |
| [rust-fs-btrfs](https://github.com/antimatter-studios/rust-fs-btrfs) | MIT | Btrfs 解析核心（`vendor/rust-fs-btrfs`） |
| [plaso](https://github.com/log2timeline/plaso) / [Sootmark](https://github.com/Sootmark) / [SecurityRonin/trash-forensic](https://github.com/SecurityRonin/trash-forensic) | Apache-2.0 / MIT | 公共测试夹具（SRUDB、JumpList、LNK、Thumbcache、Recycle Bin），许可证见 `testdata/fixtures/public-small/windows-parsers/` |

公共夹具的期望字段由 LECmd、JLECmd、rifiuti2、dissect.thumbcache、libesedb、esentutl 与 LnkParse3 独立校验。DPAPI / TBAL 离线链路参考了 [TBAL 研究](https://vztekoverflow.com/2018/07/31/tbal-dpapi-backdoor/) 与 [pypykatz](https://github.com/skelsec/pypykatz) 的算法说明；仿真取证的绕密与维护引导基于公开技术资料中的通用原理独立实现。

桌面端与前端构建于 Tauri 2、React 18、React Router、Radix UI、Tailwind CSS 4、TanStack Query/Virtual、zustand、i18next、Prism、sonner，以及 Rust 生态的 rusqlite、tantivy、fjall、serde、tokio、rayon、mimalloc 等开源项目之上，完整清单见 `Cargo.lock` 与 `pnpm-lock.yaml`。
