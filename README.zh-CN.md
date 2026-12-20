<p align="center">
  <img src="src-tauri/icons/128x128.png" alt="ClipAnchor logo" width="128" />
</p>

<h1 align="center">ClipAnchor · 剪贴锚</h1>

<p align="center">
  便携、安静、可置顶的跨平台剪贴板工作台
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

## 项目简介

ClipAnchor 是一个使用 Rust、Tauri 与 React 构建的跨平台剪贴板置顶工具。它会在后台监听文本、图片和文件复制行为，把内容整理成轻量桌面弹窗，并把非敏感内容写入本地历史记录。重要内容可以收藏、再次置顶、复制回剪贴板，也可以在历史列表中快速搜索和管理。

ClipAnchor 的核心目标是 **“便携”** 和 **“安静”**。便携布局使用程序同级 `data/` 目录，Homebrew 安装使用独立的[用户数据目录](#数据位置)。开机自启动时默认进入后台轻量模式，不弹出主界面，只保留托盘图标、剪贴板监听和数据库服务。

> 本项目仍在持续迭代。下载、安装或升级前，建议先阅读发行说明并备份重要数据。

## AI 编程提示

本项目由 AI 辅助编程完成。

正式发布或生产使用前，应由开发者复核代码，在所有目标平台重新测试，并使用自有样本验证剪贴板监听、弹窗、历史记录、自启动、安装器和更新机制等核心行为，同时确认所有第三方二进制文件的许可证合规性。

## 当前验证状态

| 平台 | 状态 | 说明 |
|---|---|---|
| Windows x64 | 已验证 | 已通过桌面启动、托盘、剪贴板、历史记录、更新和命令行基础冒烟测试。 |
| Windows x86 | 待验证 | v2.0.1 原生构建和安装包生成成功，离线完整性校验已通过。实际安装、运行、升级和卸载待验证。 |
| Windows ARM64 | 待验证 | v2.0.1 原生构建和安装包生成成功，离线完整性校验已通过。实际安装、运行、升级和卸载待验证。 |
| macOS ARM64 | 已验证 | 已通过 Apple Silicon APP/DMG 基础运行验证。 |
| macOS x64 | 待验证 | release-v1.0.2 已发布 Intel DMG，仍需在 Intel Mac 上验证运行情况。 |
| Linux x64 | 已验证 | Ubuntu x64 编译、桌面启动、托盘、剪贴板、历史记录、轻量模式自启动和核心设置均已验证。由于 Linux 桌面与 Wayland 接口无法保证跨环境一致性，全局快捷键和弹窗位置设置会在 Linux 中主动隐藏。 |
| Linux ARM64 | 待验证 | 仍需 ARM64 Linux 安装包与运行验证。 |

该表仅作为精简发布检查清单。每次发布前仍应复测长时间后台运行、开机轻量模式、安装器交接和更新分发。

## 功能特性

| 模块 | 能力 |
|---|---|
| 置顶弹窗 | 每次复制生成独立桌面弹窗，支持 Pin、Copy、Unpin、自动销毁、拖动和智能堆叠。 |
| 剪贴板类型 | 支持文本、图片、文件和混合剪贴板内容。 |
| 后台轻量模式 | 开机自启动时默认静默运行，不弹主窗口；可通过托盘恢复界面，受支持平台也可使用快捷键。 |
| 单实例运行 | 重复启动不会保留第二个长期运行进程，而是唤醒并置前已有主窗口。 |
| 历史记录 | 使用 SQLite 本地存储，支持搜索、类型过滤、文本编辑、单条删除、批量删除和历史直接置顶。 |
| 收藏保护 | 收藏内容独立显示，同时保留在普通历史记录中；常规清理时默认保留收藏项。 |
| 隐私过滤 | 默认关闭。选择「轻量」后，应用会检查复制的文本和文件路径，跳过可能包含敏感信息的内容。 |
| 快捷键 | Windows 与 macOS 支持置顶服务、历史服务、主界面、轻量模式和主题等全局操作；Linux 端隐藏该设置。 |
| 数据管理 | 支持导入/导出 JSON 或带完整属性的 CSV 历史记录、按天数清理、查看数据库位置，并管理自动轮转的运行日志。 |
| 外观设置 | 支持深色、浅色、跟随系统、界面缩放、弹窗缩放、瞬态滚动条和动画控制。 |
| 多语言 | 内置英文与简体中文，并支持可增量更新的本地扩展语言包。 |
| 本地数据 | 历史记录、设置、资源、导出文件、语言包、更新包和日志均保存在同一个数据目录中。 |

## 下载与安装

请从 [GitHub Releases](https://github.com/SELFEMO/ClipAnchor/releases) 下载安装包。Windows 请按该版本实际发布的资产选择匹配的 x64、ARM64 或 x86 包。Linux 提供 x64 包，macOS 分别提供 Apple Silicon 和 Intel 版 DMG。

1. 打开最新的 `release-vX.Y.Z` 正式版。
2. 下载与操作系统和 CPU 架构匹配的文件。
3. 安装软件。macOS 用户请打开 DMG，将左侧的 **ClipAnchor** 拖到右侧的 **Applications（应用程序）** 文件夹。复制完成后推出磁盘映像，再从“应用程序”打开 ClipAnchor。
4. 启动 ClipAnchor，并在设置中配置隐私过滤、外观、语言、数据清理策略，以及受支持平台的快捷键。

### macOS 首次启动

新构建采用 Ad-hoc 签名，尚无 Developer ID 签名及 Apple 官方公证。Cask 会保留系统隔离属性。

- **无法验证开发者**。确认来源可信且下载完整后，先尝试打开 ClipAnchor，再到“系统设置 → 隐私与安全性”中为该应用选择“仍要打开”。详见 [Apple 官方指引](https://support.apple.com/zh-cn/102445)。
- **应用已损坏**。请先停止安装，核对 CPU 架构和该版本对应 DMG 的 GitHub SHA-256 摘要。可用 `codesign --verify --deep --strict --verbose=2 "/Applications/ClipAnchor.app"` 检查已安装应用。资源被修改或内嵌代码签名无效都可能导致该提示。验签失败时，请重新下载或反馈该版本的问题。

### Homebrew

<a href="https://github.com/SELFEMO/homebrew-tap"><img src="docs/assets/selfemo-brew-tap.svg" width="56" height="56" alt="SELFEMO Homebrew Tap"></a>

[SELFEMO Homebrew Tap](https://github.com/SELFEMO/homebrew-tap) 提供 ClipAnchor 正式版。安装前可查看对应的 [macOS Cask](https://github.com/SELFEMO/homebrew-tap/blob/main/Casks/clipanchor.rb) 或 [Linux Formula](https://github.com/SELFEMO/homebrew-tap/blob/main/Formula/clipanchor.rb)。

| 操作 | macOS · Apple Silicon / Intel | Linux · x86_64 |
|---|---|---|
| 安装 | `brew install --cask selfemo/tap/clipanchor` | `brew install --formula selfemo/tap/clipanchor` |
| 升级 | `brew upgrade --cask selfemo/tap/clipanchor` | `brew upgrade --formula selfemo/tap/clipanchor` |
| 卸载 | `brew uninstall --cask selfemo/tap/clipanchor` | `brew uninstall --formula selfemo/tap/clipanchor` |

也可先执行 `brew tap selfemo/tap` 注册仓库。使用完整名称安装时，Homebrew 只信任该安装项。如需[显式授予信任](https://docs.brew.sh/Tap-Trust)，macOS 使用 `brew trust --cask selfemo/tap/clipanchor`，Linux 使用 `brew trust --formula selfemo/tap/clipanchor`。

- **macOS** — Intel 安装需要统一 Tap 中的双架构 Cask。如果配方仍仅列出 ARM64，请先使用 Intel DMG。普通卸载会保留用户数据，使用 `--zap` 则会清理应用数据和登录相关文件。
- **Linux** — 启动前请安装 `libwebkit2gtk-4.1-0`、`libgtk-3-0` 和 `libayatana-appindicator3-1` 或发行版对应的等价库。

#### 从 selfemo/clipanchor 切换

完全退出 ClipAnchor，备份实际使用的数据目录。macOS 目录为 `~/Library/Application Support/ClipAnchor`。Linux 请保持原有 `CLIPANCHOR_DATA_DIR` 或其默认路径 `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`。

1. macOS 执行 `brew uninstall --cask selfemo/clipanchor/clipanchor`，Linux 执行 `brew uninstall --formula selfemo/clipanchor/clipanchor`。**不要使用 `--zap`**，它会移除 macOS 用户数据和登录辅助程序文件。
2. 执行 `brew untap selfemo/clipanchor`，再使用上表中的安装命令。
3. 启动 ClipAnchor，检查历史记录、设置、语言包、资源和开机自启动。

### Windows

首次安装时，[Windows 安装脚本](scripts/install-windows.ps1) 从版本号最高的正式版选择与 Windows 原生架构匹配的 NSIS EXE，下载后与该资产的 GitHub SHA-256 摘要比对。校验通过后才会静默安装到指定目录。查询或校验失败时停止安装。

请在仓库根目录用 PowerShell 或命令提示符执行本地脚本。远程 `main` 上的脚本可能与当前版本不同。

```powershell
.\scripts\install-windows.ps1 -Destination 'D:\ClipAnchor'
```

```cmd
powershell -NoProfile -File .\scripts\install-windows.ps1 -Destination D:\ClipAnchor
```

省略 `-Package` 时自动选择安装包。若指定，文件名须与系统原生架构对应的名称完全一致，例如 ARM64 上可用 `-Package 'ClipAnchor_Windows_arm64.exe'`。缺少对应 EXE 时脚本停止，不切换架构，也不改用 MSI。不同语言的 MSI 可供手动安装。

若当前平台没有可用安装包，请从源码构建。升级或替换便携版前，建议先备份 `data/` 目录中的重要文件。

## 快速开始

### 环境要求

- Git
- Node.js 与 npm
- Rust 工具链
- Tauri 所需的平台编译依赖
- 在 Windows 上从源码构建所需的[开发工具](#windows-构建工具)
- macOS 或 Linux 打包所需的对应原生构建环境

#### Windows 构建工具

直接使用成品安装包请参阅[下载与安装](#下载与安装)。以下以 x64 Windows 主机为例，说明如何从源码[构建 Windows 安装包](#windows-安装包构建)。

1. 安装带 npm 的 [Node.js LTS](https://nodejs.org/en/download)。当前锁定的 Vite 支持 Node.js 20.x（从 20.19.0 起）或 22.12.0 及以上版本。通过 [rustup](https://rustup.rs/) 安装 MSVC 版 Rust 稳定工具链。在 x64 主机上，`rustc -vV` 应显示 `host: x86_64-pc-windows-msvc`。
2. 安装 [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)，勾选 **使用 C++ 的桌面开发**（Desktop development with C++）、MSVC x86/x64 工具和 Windows 10 或 11 SDK。已有安装可通过 Visual Studio Installer 的 **修改 → 单个组件** 按目标架构补装工具。
3. 如缺少 [WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/)，请用 Evergreen Bootstrapper 安装。使用 [WiX 打包 MSI](https://v2.tauri.app/distribute/windows-installer/) 时，请确认 Windows“可选功能”已启用 VBScript。Tauri 首次打包时可能需要下载 NSIS 和 WiX。

| 架构 | Rust 目标 | 原生编译工具（含 [AWS-LC 依赖](https://aws.github.io/aws-lc-rs/requirements/windows)） |
| --- | --- | --- |
| x64 | `x86_64-pc-windows-msvc` | MSVC x64。当前 rustls 配置允许 x64 使用预编译的 NASM 对象文件，NASM 可选。 |
| x86 | `i686-pc-windows-msvc` | MSVC x86 和 [NASM](https://www.nasm.us/)。 |
| ARM64 | `aarch64-pc-windows-msvc` | MSVC ARM64 构建工具和 `clang-cl`。在 Visual Studio Installer 中勾选 **C++ Clang Compiler for Windows**，可选装 **MSBuild support for LLVM (clang-cl) toolset**。 |

默认构建 x64 和 ARM64，无需 `i686` 或 NASM。在仓库根目录的命令提示符（`cmd.exe`）中执行以下命令。只构建单个架构时，按表安装对应目标和工具即可。

```cmd
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
```

仅在额外构建 x86 时安装以下工具。

```cmd
rustup target add i686-pc-windows-msvc
winget install --id NASM.NASM --exact --source winget
```

检查已安装的工具链和目标。

```cmd
node -v
npm -v
rustup show active-toolchain
rustc -vV
cargo -V
rustup target list --installed
```

构建脚本优先沿用显式指定的编译器和当前 `PATH`。若当前终端找不到工具，脚本会查找 Windows 已保存的用户和系统路径、NASM 和 LLVM 的常用安装目录（含带版本号的 LLVM 目录），以及 Visual Studio 的 `clang-cl` 目录。找到的工具目录仅加入构建子进程的环境，可在原终端重试，无需手动设置 `PATH`。另见 [Tauri 环境准备](https://v2.tauri.app/start/prerequisites/)。

### 开发运行

```bash
git clone https://github.com/SELFEMO/ClipAnchor.git
cd ClipAnchor
npm install
npm run desktop:dev
```

必须在克隆后的 `ClipAnchor` 目录内执行 `npm install` 和 `npm run desktop:dev`。若在上级目录执行，会因找不到 `package.json` 出现 `Could not read package.json` 错误。

需要干净重建时，请执行：

```bash
npm run clean
```

项目根目录包含 `.cargo/config.toml`，Cargo 会使用其中配置的 sparse 注册表设置解析 Rust 依赖。

### 查看已安装版本

```powershell
clipanchor.exe --version
clipanchor.exe -V
```

macOS 和 Linux 使用安装后的 `clipanchor` 可执行文件并传入相同参数。该命令只输出软件版本并立即退出，不会打开主窗口，也不会启动剪贴板监听服务。

### 构建安装包

```bash
npm run desktop:build
```

macOS 和 Linux 请按目标架构选择下列命令。

```bash
npm run desktop:build:macos-arm64
npm run desktop:build:macos-x64
npm run desktop:build:linux-x64
```

在 Ubuntu 上首次构建 Linux x64 包前，请先安装 Tauri 原生依赖：

```bash
sudo apt update
sudo apt install -y build-essential curl wget file libssl-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libwebkit2gtk-4.1-dev
rustup target add x86_64-unknown-linux-gnu
npm run desktop:build:linux-x64
```

#### Windows 安装包构建

先安装 [Windows 构建工具](#windows-构建工具)，再在仓库根目录用 `cmd.exe` 执行以下命令，默认构建 x64 和 ARM64。

```cmd
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:windows:all
```

脚本先构建并收集 x64 产物，再构建 ARM64，共生成[六个安装包](#构建产物命名)，均写入 `release/`。每个架构包含一个可选择英语或简体中文的 NSIS EXE 和两个 MSI（`en-US`、`zh-CN`）。

默认构建完成后，可用 `npm run desktop:build:windows-x86` 追加三个 x86 安装包。若要从头构建全部九个安装包，直接使用以下命令，只清理一次、安装一次依赖。

```cmd
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:windows:all && npm run desktop:build:windows-x86
```

任一步失败，构建即停止。`clean` 会删除 `node_modules/` 和 `src-tauri/target/`，保留 `release/`。默认构建会保留其中已有的 x86 安装包，请根据本次日志中的 `Copied` 记录识别新生成的文件。

已安装依赖时，可直接执行以下任一单架构命令，无需重复清理。只构建本机架构时使用 `npm run desktop:build`。

```cmd
npm run desktop:build:windows-x64
npm run desktop:build:windows-x86
npm run desktop:build:windows-arm64
```

##### Windows 构建常见问题

先确认失败的目标架构，再看对应构建脚本的最终错误。如果 `aws-lc-sys` 先报告 `stdalign_check.c` 或 `D9025` 警告，随后因 `NASM command not found!` 退出，请先解决 NASM 问题。

| 报错 | 处理方法 |
| --- | --- |
| `requires nasm.exe` 或 `NASM command not found` | 安装 [NASM](#windows-构建工具)，或使用已安装的 `nasm.exe` 完整路径加 `-version` 确认其可用，再重试 x86 构建。 |
| `requires clang-cl` | 构建 ARM64 时，安装 [Clang 组件](#windows-构建工具)或 Windows 版 [LLVM](https://github.com/llvm/llvm-project/releases)。 |
| `link.exe not found` 或找不到 `kernel32.lib` | 在 Visual Studio Installer 中检查目标架构的 MSVC 和 Windows SDK。在对应架构的开发人员命令提示符中执行 `where cl` 和 `where link`。普通命令提示符可能找不到已安装的工具。 |
| `can't find crate for core` | 用 `rustup show active-toolchain` 确认当前工具链，再用 `rustup target add` 补装缺少的 [Rust 目标](#windows-构建工具)。 |
| `failed to run light.exe` | 查看前面的 WiX 报错，检查 WiX 是否下载成功，并在 Windows“可选功能”中启用 VBScript。 |
| `Missing script: "desktop:build:windows:all"` | 确认当前目录同时包含 `package.json` 和 `src-tauri/`，并检查当前版本的 `package.json` 是否定义了该脚本。 |

#### macOS 双架构构建

首次在 macOS 上构建两个架构时，先添加两个 Rust 目标，再从仓库根目录执行双架构构建。

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run desktop:build:macos:all
```

脚本先构建并收集 ARM64 产物，成功后再构建 x64，中途不清理。`release/` 会分别保留两个架构的 APP 和 DMG。只构建本机架构时使用 `npm run desktop:build`。

#### 构建输出与安装包格式

Tauri 会把安装包输出到 `src-tauri/target/release/bundle/`；指定 target 时会输出到 `src-tauri/target/<target-triple>/release/bundle/`。项目脚本随后会把可分发产物整理到根目录 `release/`。

Linux 构建目标包含 DEB 和 RPM，Windows 包含 NSIS 和 MSI。macOS 请在已登录的图形桌面会话中执行 `npm run desktop:build`。如系统提示，请允许自动化控制 Finder，以便 Tauri 在双语背景上放置可拖动的应用和“应用程序”快捷入口。当前构建流程未包含 Developer ID 签名和公证。

Tauri 通过 `bundle.macOS.signingIdentity = "-"` 为完整应用签名后生成 DMG。收集脚本会核对原始应用、只读挂载的 DMG 内 `ClipAnchor.app` 和 `release/` 中独立副本的签名、资源封装、应用标识、版本与 CPU 架构。任一检查失败都会终止构建。对外分发请使用对应架构的 DMG。

## Linux 桌面说明

### 调整弹窗位置限制

Linux 端暂不提供“**调整弹窗位置**”设置。Wayland 下顶层窗口位置由桌面合成器统一管理，应用无法可靠强制指定绝对屏幕坐标，因此 ClipAnchor 会在 Linux 中隐藏该设置，避免向用户展示可能无效的选项。弹窗仍保持置顶，并可在 Pin 后手动拖动。

### 全局快捷键限制

Linux 端会隐藏全局快捷键设置。不同发行版与桌面会话的 Wayland 门户、授权策略和 GNOME 快捷键行为不一致，无法保证稳定生效，因此 ClipAnchor 不展示可能无效的入口；相关操作可通过托盘菜单和主界面完成。

### 开机自启动

Linux 自启动项写入 `$XDG_CONFIG_HOME/autostart/clipanchor.desktop`；未设置 `XDG_CONFIG_HOME` 时使用 `~/.config/autostart/clipanchor.desktop`。登录后 ClipAnchor 直接进入轻量模式。

## 使用方法

1. 启动 ClipAnchor，确认“置顶服务”和“历史记录服务”处于开启状态。
2. 复制文本、图片或文件，桌面会出现紧凑弹窗。
3. 点击 **Pin** 后，弹窗保持置顶，并显示 **Copy**、**Unpin** 等操作。
4. 在「剪贴板」或「收藏夹」的固定顶栏搜索当前列表，或点「新增文本」。从「收藏夹」新增的文本会自动收藏。记录卡片上可收藏、编辑文本或重新置顶。
5. 在设置页面调整主题、语言、缩放、隐私过滤、自动销毁时间和数据清理策略；快捷键仅在受支持平台显示，Linux 同时隐藏快捷键和弹窗位置设置。
6. 开启自启动后，下次登录系统时 ClipAnchor 会进入后台轻量模式；双击托盘图标或点击“显示 ClipAnchor”可恢复主窗口，Windows 与 macOS 也可使用已配置快捷键。

**检索与复制**　Windows 和 macOS 上，用全局主窗口快捷键唤回「剪贴板」或「收藏夹」时，搜索框会选中原搜索词，保留筛选和勾选。按 ↑ 或 ↓ 定位，按回车复制。设置输入和打开的对话框会保留焦点。默认的「智能处理」仅在通过全局快捷键唤起后成功复制时收起主窗口。也可在「复制后主窗口」中选择「始终保持」或「始终收起」。该设置同样适用于双击记录和点击复制按钮。

**macOS 关窗与退出**　点红键或在主窗口按 ⌘W 会收起窗口，后台服务继续运行。按 ⌘Q 或从侧栏、托盘选择退出可结束程序。「Dock 图标」默认「始终显示」，也可选「关闭主窗口后隐藏」或「始终隐藏」。最小化不算关窗。图标隐藏时，可通过菜单栏状态图标或全局快捷键唤回主窗口。

**自动进入 Lite**　在「设置 → 尺寸与时间」中开启此项后，主窗口连续失焦 5 分钟会进入轻量模式，延时可调为 1–180 分钟。此项默认关闭。重新聚焦或关窗会取消计时，编辑文本或有未保存的设置输入时不会自动进入。Lite 期间 macOS 暂时隐藏 Dock 图标，重新打开主窗口后按原偏好显示。

## 扩展语言包

ClipAnchor 内置英文和简体中文，其他语言可通过本地 JSON 扩展语言包加载。

### 翻译参考文件

制作语言包时请参考：

- 英文原始文案与权威键名：[`src/locales/en.js`](src/locales/en.js)
- 公开 JSON 模板：[`docs/i18n/language-pack.template.json`](docs/i18n/language-pack.template.json)
- 详细翻译说明：[`docs/i18n/README.md`](docs/i18n/README.md)

请复制 `src/locales/en.js` 中 `messages` 对象的键名，只翻译值，不要翻译、删除或随意修改键名。

### 最小兼容结构

```json
{
  "format": "clipanchor-language-pack",
  "code": "fr",
  "label": "French",
  "native_name": "Français",
  "source": "manual",
  "source_locale": "en",
  "messages": {
    "settings": "Paramètres",
    "cancel": "Annuler",
    "ok": "OK"
  },
  "message_status": {}
}
```

以上内容仅用于展示格式，不是完整语言包。对外发布的语言包应包含 `src/locales/en.js` 中当前所有界面键。

语言包要求：

- 文件编码必须为 UTF-8；
- 必须是合法 JSON，不能包含注释或末尾多余逗号；
- `messages` 必须是对象，键和值都应为字符串；
- 必须保留 `{language}`、`{count}`、`{error}`、`{days}` 等占位符；
- 必须保留 `\n`、`\"` 等 JSON 转义含义；
- 不要在语言包中保存 API Key、剪贴板内容或其他私密数据；
- 手工制作的语言包可以先将 `message_status` 留空。

### 文件名与语言代号标准

文件名应采用 IETF BCP 47 风格的语言标签：

| 语言 | 文件名 |
|---|---|
| 日语 | `ja.json` |
| 法语 | `fr.json` |
| 德语 | `de.json` |
| 西班牙语 | `es.json` |
| 巴西葡萄牙语 | `pt-BR.json` |
| 繁体中文（台湾） | `zh-TW.json` |
| 塞尔维亚语（拉丁字母） | `sr-Latn.json` |

命名规则：

- 使用连字符 `-`，不要使用下划线 `_`；
- 主语言通常小写，例如 `fr`、`ja`；
- 书写系统首字母大写，例如 `Latn`、`Hant`；
- 国家或地区通常大写，例如 `BR`、`TW`；
- 不要使用空格或 `French.json` 等显示名称；
- JSON 中的 `code` 应与文件名去掉 `.json` 后一致；
- `auto`、`en`、`en-*`、`zh`、`zh-CN` 和 `zh-Hans*` 属于自动或内置语言范围。

### 安装语言包

将完成的 JSON 文件复制到：

```text
data/locales/
```

返回 ClipAnchor 设置页，点击“打开语言目录”右侧的“刷新语言包”。后端会立即重新扫描当前 `data/locales/`，无需退出托盘进程或重启软件。

### 增量更新判断

ClipAnchor 会将扩展语言包与当前英文界面文案进行比较：

| 状态 | 判断方式 | 处理 |
|---|---|---|
| 缺失项 | 英文源文件存在该键，但语言包 `messages` 中不存在 | 加入更新集合。 |
| 原文已变化 | 当前英文文本与已记录的 `source_hash` 不一致 | 标记为过期。 |
| 已删除项 | 语言包存在该键，但当前英文源文件已不存在 | 在本地删除，不调用翻译接口。 |
| 人工修改 | 当前译文与已记录的 `translation_hash` 不一致 | 设置 `modified: true` 并保留人工译文。 |
| 文件损坏 | JSON 无法解析、结构无效或没有可用 `messages` | 标记为损坏，要求修复或重新生成。 |

`source_hash` 和 `translation_hash` 只是用于判断文本是否变化的轻量指纹，不是安全加密哈希。

增量更新遵循以下原则：

1. 只翻译缺失项和英文原文发生变化的项；
2. 未变化译文直接复用；
3. 已从英文源文件删除的键只在本地清理；
4. 检测到人工修改时不自动覆盖；
5. 人工修改项对应的英文原文后来发生变化时，应由译者重新复核语义。

### 常见问题

- **有可用更新**：语言包仍可使用，但存在缺失、变化或已删除的键；
- **文件错误/损坏**：文件不能被安全加载，需要修复或重新生成；
- 语言没有显示时，请确认文件位于 `data/locales/`、扩展名为 `.json`、文件名是有效语言标签，并且 JSON 格式正确；
- 修改文件后点击“刷新语言包”即可重新读取；若文件仍未显示，请检查设置页展示的实际语言目录路径；
- 界面出现英文回退通常表示某些键缺失；
- 占位符显示异常通常表示原始 `{...}` 占位符被修改或删除。

## 数据位置

请在完全退出 ClipAnchor 后备份整个活动数据目录。便携布局使用可执行文件同级的 `data/`。Homebrew 安装的数据保存在软件包外。

- macOS 使用 `~/Library/Application Support/ClipAnchor`。
- Linux Homebrew 使用 `CLIPANCHOR_DATA_DIR`，默认路径为 `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`。

下图展示数据目录中的内容。

```text
data/
├── clipanchor.db
├── settings.json
├── locales/
├── resources/
├── exports/        # JSON 和 CSV 历史导出均包含记录属性。
├── updates/
└── logs/
    ├── clipanchor.log
    └── clipanchor-*.log
```

日志会在当前文件过大时自动轮转。设置 → 日志管理中提供日志占用、保留天数、打开日志目录、刷新和清理入口。

迁移便携版时，请一并复制程序和同级 `data/` 目录，替换前先备份。

## 隐私与数据安全

ClipAnchor 会处理用户复制的文本、图片和文件路径。

- 不要在公共设备上长期保留敏感剪贴板内容；
- 根据实际需要设置隐私过滤、内容类型过滤和数据清理规则；
- 提交 Issue 前，应对日志和截图进行脱敏；
- 不要将 `data/`、`.env`、API Key、签名证书、私钥或本机构建凭据提交到 Git；
- 清理本地数据前，请先备份需要保留的记录。

## 更新通道

设置中开启 **自动更新** 后，ClipAnchor 启动时会在后台静默检查 GitHub Releases。启动检查处于检查中、无更新、普通失败或云端版本没有当前平台兼容安装包时，不会自动弹出更新卡片。

只有兼容安装包已经准备完成时才会主动提示。网络或下载失败只在手动检查窗口中展示，不会留下反复触发的启动提示。

点击 **检查更新** 可查看进度和结果。应用仅选择 `release-vX.Y.Z` 正式版。预发布版可从 [Releases](https://github.com/SELFEMO/ClipAnchor/releases) 手动下载。

- Windows 更新按正在运行的应用架构（x64、ARM64 或 x86）选择 NSIS EXE，传入 `/S`，便携布局再传入 `/D=` 指定当前目录。缺少对应 EXE 时不切换架构，也不改用 MSI。NSIS 升级后如果仍有旧 WiX 安装项，请勿直接卸载该项，以免删除便携目录内的文件。
- macOS 选择对应架构的 DMG，替换前验证暂存应用的完整签名。旧应用包内遗留的数据会备份到 `~/Library/Application Support/ClipAnchor/legacy-bundle-data-<本次安装编号>`。
- Linux 系统包根据发行版选择对应的 DEB 或 RPM。解压版请通过原渠道手动更新。
- Homebrew 用户请使用上表的升级命令。应用通过 Caskroom 中的应用链接或 Linux Cellar 路径识别受管理的副本，识别后会跳过安装包下载。

**从 1.0.2 升级**。该版本客户端仍依赖独立校验文件。首次升级到不附带该文件的版本时，请使用 Homebrew 或手动安装对应安装包。此后新客户端会直接使用 GitHub 提供的摘要。

若 `data/updates/` 中已有资产 URL 指纹、服务端预期大小和 SHA-256 均一致的完整安装包，才会直接复用。下载只允许 HTTPS GitHub 主机，并先写入同目录临时文件再重命名。用户点击 **立即更新** 时，安装路径必须位于 `data/updates/` 且与下载元数据一致；后端再通过独立平台脚本交接安装，并在支持的平台上于覆盖成功后重启 ClipAnchor。

## 项目结构

| 路径 | 作用 |
|---|---|
| `src/index.html` | 主应用的 Vite 入口。构建后输出 `dist/index.html`，供 Tauri 主窗口和弹窗加载。 |
| `src/` | React 前端，包括主界面、剪贴板页、设置页、弹窗页、接口封装、多语言、Hooks 和全局样式。 |
| `src/locales/` | 内置英文与简体中文界面文案。 |
| `src-tauri/` | Rust/Tauri 后端，包括剪贴板监听、数据库、托盘、自启动、快捷键、单实例、更新和窗口控制。产品版本只写在 `src-tauri/Cargo.toml`；安装包继承该版本，npm 包版本也从这里同步。 |
| `data/` | 便携运行数据目录，用于保存数据库、设置、语言包、资源、导出文件、更新包和日志。 |
| `docs/index.html` | 独立官网页面，用于 GitHub Pages 或静态托管，不参与桌面应用运行。 |
| `docs/i18n/` | 可公开发布的扩展语言包说明与 JSON 模板。 |
| `scripts/` | 开发、校验、清理、构建产物收集和便携包打包脚本。 |
| `release/` | 构建收集的安装包及 macOS 独立应用副本。 |

## 构建产物命名

收集脚本为安装包和本地应用副本使用以下固定名称。

```text
ClipAnchor_Windows_x64_en-US.msi
ClipAnchor_Windows_x64_zh-CN.msi
ClipAnchor_Windows_x64.exe
ClipAnchor_Windows_x86_en-US.msi
ClipAnchor_Windows_x86_zh-CN.msi
ClipAnchor_Windows_x86.exe
ClipAnchor_Windows_arm64_en-US.msi
ClipAnchor_Windows_arm64_zh-CN.msi
ClipAnchor_Windows_arm64.exe
ClipAnchor_macOS_arm64.app
ClipAnchor_macOS_arm64.dmg
ClipAnchor_macOS_x64.app
ClipAnchor_macOS_x64.dmg
ClipAnchor_Linux_x64.deb
ClipAnchor_Linux_x64.rpm
```

实际输出取决于当前操作系统、CPU 架构和已安装的 Tauri 打包工具链。

### 发布到 Homebrew

1. 确认 `src-tauri/Cargo.toml` 的 `[package].version`，从同一提交构建各平台安装包，检查 macOS 签名结果。清理脚本保留 `release/`，请只选取本次构建的安装包。
2. 创建与 Cargo 版本一致的 `release-vX.Y.Z` 草稿。按实际产物上传两个架构的 DMG、DEB 和 RPM。每个发布的 Windows 架构（默认 x64 和 ARM64，可选 x86）分别上传一个 NSIS EXE 和两个语言版本的 MSI。独立应用副本留在本地，无需生成或上传独立校验文件。
3. 确认每个 [GitHub 发布资产](https://docs.github.com/en/rest/releases/assets) 的状态为 `uploaded`，摘要为 `sha256:` 加 64 位十六进制值。正式版不要勾选 **Set as a pre-release**。预发布版使用 `pre-release-vX.Y.Z` 并勾选该选项。
4. 发布后查看 [Homebrew 工作流](.github/workflows/homebrew.yml)。工作流通过 Release ID 读取资产并核对标签与 Cargo 版本。两个 DMG 齐备才能更新 Cask，Linux Formula 单独使用 x64 DEB。缺包或上传未完成时保留对应配方。已上传的目标资产摘要无效时，整次停止写入。

工作流以 `contents: read` 读取 ClipAnchor。现有 `HOMEBREW_TAP_TOKEN` 仅需对 `SELFEMO/homebrew-tap` 具有 **Contents → Read and write** 权限。工作流使用本仓库的[模板](.github/homebrew/)，只向 Tap 的 `main` 推送有变化的 ClipAnchor 配方。根目录旧配方继续冻结，等待安装与迁移验收。

**手动补同步**。补齐资产或处理推送冲突后，打开 [Publish ClipAnchor to Homebrew](https://github.com/SELFEMO/ClipAnchor/actions/workflows/homebrew.yml)，选择 **Run workflow** 和 `main` 分支，在 `release_tag` 填写原标签，例如 `release-v1.0.2`。工作流使用当前同步逻辑和原标签的 Cargo 版本。各配方分别跳过历史版本，内容不变时不提交。

禁止替换正式标签下的同名安装包。修复时请提升补丁版本号。同一标签已写入配方的摘要发生变化时，同步会失败。GitHub 摘要用于验证下载内容与上传资产一致，无法证明开发者身份，也无法单独防范发布账号失陷。

## 提交问题

提交 Issue 时，建议提供：

- 操作系统及版本；
- ClipAnchor 版本；
- 清晰的复现步骤；
- 期望行为和实际行为；
- 已脱敏的日志；
- 必要的截图或录屏。

请勿公开剪贴板原文、访问令牌、私人路径或其他敏感信息。

## 参与开发

1. Fork 本仓库并创建范围明确的分支；
2. 安装依赖并确认开发模式可以正常启动；
3. 保持英文和简体中文的界面键同步；
4. 修改界面文案时，同时更新两份内置语言文件；
5. 新增或修改英文键后，检查扩展语言包的增量更新行为；
6. 提交前运行项目现有的构建、格式和静态检查；
7. 发起 Pull Request，并说明变更内容和验证方式。

推荐提交信息格式：

```text
feat: add clipboard filter
fix: preserve manually edited translations
docs: improve language-pack guide
```

## 许可证

ClipAnchor 使用 Apache License 2.0 许可证。完整许可证正文见根目录 [`LICENSE`](LICENSE)。

## 数据安全与恢复

- 设置无法读取时，剪贴板捕获保持暂停，并保留原始文件；修复保存会另外保留损坏输入的副本。
- 暂停期间的剪贴板变化会跳过。恢复时重新建立基线，只捕获之后的新复制操作。
- 关闭历史服务时，弹窗编辑仅保留在临时内容中；主动收藏才保存最新内容。窗口置顶仅控制窗口持续显示。
- 图片及缩略图在历史或活动弹窗仍引用时保留；最后一个引用移除后一起释放，清理失败会在维护或启动时重试。
- 翻译凭据分别使用 Windows DPAPI、macOS Keychain、Linux Secret Service（需要 `secret-tool`）。安全存储不可用时，界面明确提示仅会话有效；普通设置和弹窗事件不包含密钥。
- JSON/CSV 历史导出保存元数据与资源路径，不内嵌跨设备图片备份。导入先验证全部记录及资源，再提交整个批次。
- 自动安装前必须核对目标安装包的 GitHub SHA-256 摘要。摘要缺失、无效或下载内容不匹配时停止安装，并提供该版本的发布页。
