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

**主线 v2.1.0 尚未发布。** 该版本在 Windows 和 macOS 上新增「快捷键入」，可将最近复制的文本或保存的片段直接粘贴到当前输入框。最新正式版 [release-v2.0.1](https://github.com/SELFEMO/ClipAnchor/releases/tag/release-v2.0.1) 尚不含此功能。

ClipAnchor 的核心目标是 **“便携”** 和 **“安静”**。便携布局使用程序同级 `data/` 目录，Homebrew 安装使用独立的[用户数据目录](#数据位置)。开机自启动时默认进入后台轻量模式，不弹出主界面，只保留托盘图标、剪贴板监听和数据库服务。

> 本项目仍在持续迭代。下载、安装或升级前，建议先阅读发行说明并备份重要数据。

## AI 编程提示

本项目由 AI 辅助编程完成。

正式发布或生产使用前，应由开发者复核代码，在所有目标平台重新测试，并使用自有样本验证剪贴板监听、弹窗、历史记录、自启动、安装器和更新机制等核心行为，同时确认所有第三方二进制文件的许可证合规性。

## 当前验证状态

**v2.1.0**　在 Apple Silicon（ARM64）本机上已完成发布构建，独立应用和 DMG 内的应用均通过严格签名校验。安装后的首次启动、权限授予和快捷键入功能仍待验收。Windows、Linux 和 Intel Mac 尚未验收。

### v2.0.1 及更早版本的构建记录

v2.0.1 开发版的两条双架构构建命令均已成功执行。本轮 `npm run desktop:build:windows:all` 生成六个安装包，`npm run desktop:build:linux:all` 生成四个软件包。

| 平台 | 架构 | 构建与打包 | 运行与升级 |
|---|---|---|---|
| Windows | x64 | 本轮生成一个 NSIS EXE 和两个 MSI（`en-US`、`zh-CN`）。 | 此前已通过桌面启动、托盘、剪贴板、历史记录、更新和命令行基础冒烟测试。 |
| Windows | ARM64 | 本轮生成一个 NSIS EXE 和两个 MSI（`en-US`、`zh-CN`）。此前原生构建的安装包已通过离线完整性校验。 | Windows ARM64 真机待验证。 |
| Windows | x86 | 此前原生构建和打包成功，安装包已通过离线完整性校验。本轮未重建。 | x86 真机安装、运行、升级和卸载待验证。 |
| Linux | x64 | 本轮生成一个 DEB 和一个 RPM。此前已在 Ubuntu x64 上完成原生构建。 | 此前的 Ubuntu x64 冒烟测试覆盖了桌面启动、托盘、剪贴板、历史记录、轻量模式自启动和核心设置。 |
| Linux | ARM64 | 本轮生成一个 DEB 和一个 RPM。此前已在 Ubuntu x64 上完成交叉编译和链接。 | Linux ARM64 真机待验证。 |
| macOS | ARM64 | 本地已成功构建 APP 和 DMG。 | 此前已在 Apple Silicon 上通过 APP/DMG 运行冒烟测试。 |
| macOS | x64 | 本地已成功构建 APP 和 DMG。`release-v1.0.2` 已发布 Intel DMG。 | Intel Mac 真机待验证。 |

本地重新构建的四个 v2.0.1 Linux 安装包均已通过离线检查，确认了包完整性、ELF 架构和 `secret-tool` 强制依赖声明。两个架构的便携目录此前已通过完整性及架构检查。全局快捷键和窗口定位的现有限制见 [Linux 桌面说明](#linux-桌面说明)。

这些产物仍需在对应目标系统上验证安装、桌面运行、应用内升级和卸载。macOS 和 Linux 还需验证通过 Homebrew Tap 安装的流程。

该表仅作为精简发布检查清单。每次发布前仍应复测长时间后台运行、开机轻量模式、安装器交接和更新分发。

## 功能特性

| 模块 | 能力 |
|---|---|
| 置顶弹窗 | 复制的内容显示在独立桌面弹窗中，支持 Pin、Copy、Unpin、自动销毁、拖动和智能堆叠。 |
| 剪贴板类型 | 支持文本、图片、文件和混合剪贴板内容。 |
| 后台轻量模式 | 开机自启动时默认静默运行，不弹主窗口；可通过托盘恢复界面，受支持平台也可使用快捷键。 |
| 单实例运行 | 重复启动不会保留第二个长期运行进程，而是唤醒并置前已有主窗口。 |
| 历史记录 | 使用 SQLite 本地存储，支持搜索、类型过滤、文本编辑、单条删除、批量删除和历史直接置顶。 |
| 收藏保护 | 收藏内容独立显示，同时保留在普通历史记录中；常规清理时默认保留收藏项。 |
| 快捷键入 | Windows 默认按 **Ctrl+Alt+J**，macOS 默认按 **Control+Option+J**。仅支持可编辑的非密码文本框。快捷键入写入剪贴板的内容不会重复记入历史。 |
| 隐私过滤 | 默认关闭。选择「轻量」后，应用会检查复制的文本和文件路径，跳过可能包含敏感信息的内容。 |
| 快捷键 | Windows 与 macOS 支持快捷键入、置顶服务、历史服务、主界面、轻量模式和主题等全局操作；Linux 端隐藏该设置。 |
| 数据管理 | 支持导入/导出 JSON 或带完整属性的 CSV 历史记录、按天数清理、查看数据库位置，并管理自动轮转的运行日志。 |
| 外观设置 | 支持深色、浅色、跟随系统、界面缩放、弹窗缩放、瞬态滚动条和动画控制。 |
| 多语言 | 内置英文与简体中文，并支持可增量更新的本地扩展语言包。 |
| 本地数据 | 历史记录、设置、资源、语言包、更新包和日志保存在同一个数据目录中。导出历史记录时，可在系统保存对话框中选择保存位置。 |

## 下载与安装

请从 [GitHub Releases](https://github.com/SELFEMO/ClipAnchor/releases) 下载安装包。Windows 请按该版本实际发布的资产选择匹配的 x64、ARM64 或 x86 包。Linux 请按[处理器架构和包型](#linux-安装包)选择。macOS 分别提供 Apple Silicon 和 Intel 版 DMG。

1. 打开最新的 `release-vX.Y.Z` 正式版。
2. 下载与操作系统和 CPU 架构匹配的文件。
3. 安装软件。macOS 用户请打开 DMG，将左侧的 **ClipAnchor** 拖到右侧的 **Applications（应用程序）** 文件夹。复制完成后推出磁盘映像，再从“应用程序”打开 ClipAnchor。
4. 启动 ClipAnchor，并在设置中配置隐私过滤、外观、语言、数据清理策略，以及受支持平台的快捷键。

### Linux 安装包

ClipAnchor 面向使用 glibc 的 GNU/Linux。在目标机器上运行 `uname -m`，`x86_64` 选 **x64**，`aarch64` 选 **ARM64**。请按检测结果核对[官网下载页](https://selfemo.github.io/ClipAnchor/#download)的预选架构。若浏览器无法识别，请手动选择。按发行版选择 DEB 或 RPM，升级时保持原包型。

请核对所选版本实际发布的文件。例如，[release-v1.0.2](https://github.com/SELFEMO/ClipAnchor/releases/tag/release-v1.0.2) 的 Linux 安装包仅有 x64 版。若缺少所需架构或包型，请[从源码构建](#linux-安装包构建)或等待对应文件发布。

在下载目录运行 `sha256sum ./ClipAnchor_Linux_x64.deb`，将文件名换成实际下载的文件名。逐位比对该文件的 GitHub SHA-256 摘要，摘要缺失或不一致时停止安装。升级或卸载前请完全退出 ClipAnchor，并备份[实际使用的数据目录](#数据位置)。

| 包管理器 | 安装 x64 版 | 安装 ARM64 版 | 卸载 |
|---|---|---|---|
| [APT](https://ubuntu.com/server/docs/how-to/software/package-management/) | `sudo apt install ./ClipAnchor_Linux_x64.deb` | `sudo apt install ./ClipAnchor_Linux_arm64.deb` | `sudo apt remove clip-anchor` |
| [DNF](https://dnf.readthedocs.io/en/latest/command_ref.html) | `sudo dnf install ./ClipAnchor_Linux_x64.rpm` | `sudo dnf install ./ClipAnchor_Linux_arm64.rpm` | `sudo dnf remove clip-anchor` |

两种安装包的软件包名均为 `clip-anchor`，主程序均安装到 `/usr/bin/clipanchor`。请勿混装不同渠道的副本，保留包管理器的依赖和签名检查。桌面运行需要 GTK 3、WebKitGTK 4.1 和 Ayatana AppIndicator，各发行版的软件包名称可能不同。

**兼容性。** 在 Ubuntu 26.04.1 LTS（glibc 2.43）上构建的两个 v2.0.1 主程序均需要 `GLIBC_2.39` 符号版本，旧系统可能无法加载。目前尚未确定各发行版的最低支持版本。面向旧系统构建时请参考 [Tauri 构建环境选择说明](https://v2.tauri.app/distribute/debian/)。

#### Linux 翻译密钥

要在重启后继续使用翻译 API 密钥，ClipAnchor 需要 [`secret-tool`](https://manpages.ubuntu.com/manpages/resolute/man1/secret-tool.1.html)，并通过当前桌面会话的 Secret Service 访问已解锁的密钥环。重新构建的 x64 和 ARM64 安装包均已声明强制依赖，DEB 的 `Depends` 包含 `libsecret-tools`，RPM 的 `Requires` 包含 `/usr/bin/secret-tool`。APT 和 DNF 可从已启用的软件源解析这些依赖。

若旧版提示“Stored credentials are unavailable”，请先按下表前两项排查，保留原有设置和密钥环。

| 提示 | 处理方法 |
|---|---|
| 找不到或无法运行 `secret-tool` | 运行 `command -v secret-tool` 并检查文件是否可执行。若缺失，Debian 或 Ubuntu 用户可执行 `sudo apt install libsecret-tools`。使用 DNF 时，先用 [`dnf provides /usr/bin/secret-tool`](https://dnf.readthedocs.io/en/latest/command_ref.html#provides-command) 查询提供该命令的软件包，再安装对应软件包。完成后重启 ClipAnchor。 |
| Secret Service 不可用、密钥环已锁定或请求超时 | 检查当前桌面会话的密钥环服务，处理待确认的解锁请求并重启 ClipAnchor。若提示更改仅在本次会话中有效，恢复访问后请重新输入密钥。 |
| 凭据无法读取、数据损坏或保存校验失败 | 保留原始数据，检查密钥环和[当前数据目录](#数据位置)的访问权限后再试。校验失败时，尚不能确认密钥是否已保存。 |
| 旧凭据清理未完成 | ClipAnchor 已验证密钥保存成功，但可能仍有旧凭据文件。请妥善保管这些文件，不要将其附在日志或问题反馈中。 |

### macOS 首次启动

新构建采用 Ad-hoc 签名，尚无 Developer ID 签名及 Apple 官方公证。Cask 会保留系统隔离属性。

- **无法验证开发者**。确认来源可信且下载完整后，先尝试打开 ClipAnchor。如果“系统设置 → 隐私与安全性”中出现 ClipAnchor 的“仍要打开”按钮，可按 [Apple 官方指引](https://support.apple.com/zh-cn/102445)操作。
- **应用已损坏**。请先停止安装，核对 CPU 架构和该版本对应 DMG 的 GitHub SHA-256 摘要。可用 `codesign --verify --deep --strict --verbose=2 "/Applications/ClipAnchor.app"` 检查已安装应用。资源被修改或内嵌代码签名无效都可能导致该提示。验签失败时，请重新下载或反馈该版本的问题。

### macOS 快捷键入权限

快捷键入需要授权才能定位当前输入框并粘贴你选中的文本。在「设置」中或「快捷键入」页的授权提示中选择「打开授权引导」，按引导打开的系统设置页面操作。此权限与首次打开时的 Gatekeeper 检查相互独立，无法解决“应用已损坏”提示。

- **macOS 27 之前**使用「辅助功能」，**macOS 27.0–27.2** 使用「设备控制和数据访问」。在对应列表中打开 ClipAnchor 旁的开关。如果找不到，可将引导中的应用图标拖入列表，或点「＋」选取当前运行的 ClipAnchor.app。
- **macOS 27.3 及以上**　在「系统与 App 保护覆盖」中点「＋」，从最近请求中选择 ClipAnchor。若未列出，点「选择 App…」选取当前运行的副本。只选择需要粘贴到的目标应用，然后确认。

点「在访达中显示」可定位当前副本。开发时如果直接运行应用包外的可执行文件，引导不会显示可拖动图标，访达会定位本次运行的可执行文件。请按该进程的实际请求授权。引导检测到授权后，在已授权的应用中试用窗口显示的快捷键。若仅完成复制，可按 **⌘V** 手动粘贴。

### Homebrew

<a href="https://github.com/SELFEMO/homebrew-tap"><img src="docs/assets/selfemo-brew-tap.svg" width="56" height="56" alt="SELFEMO Homebrew Tap"></a>

[SELFEMO Homebrew Tap](https://github.com/SELFEMO/homebrew-tap) 提供 ClipAnchor 正式版。安装前可查看对应的 [macOS Cask](https://github.com/SELFEMO/homebrew-tap/blob/main/Casks/clipanchor.rb) 或 [Linux Formula](https://github.com/SELFEMO/homebrew-tap/blob/main/Formula/clipanchor.rb)。

| 操作 | macOS · Apple Silicon / Intel | Linux · x64 / ARM64（以配方为准） |
|---|---|---|
| 安装 | `brew install --cask selfemo/tap/clipanchor` | `brew install --formula selfemo/tap/clipanchor` |
| 升级 | `brew upgrade --cask selfemo/tap/clipanchor` | `brew upgrade --formula selfemo/tap/clipanchor` |
| 卸载 | `brew uninstall --cask selfemo/tap/clipanchor` | `brew uninstall --formula selfemo/tap/clipanchor` |

也可先执行 `brew tap selfemo/tap` 注册仓库。使用完整名称安装时，Homebrew 只信任该安装项。如需[显式授予信任](https://docs.brew.sh/Tap-Trust)，macOS 使用 `brew trust --cask selfemo/tap/clipanchor`，Linux 使用 `brew trust --formula selfemo/tap/clipanchor`。

- **macOS** — Intel 安装需要统一 Tap 中的双架构 Cask。如果配方仍仅列出 ARM64，请先使用 Intel DMG。普通卸载会保留用户数据，使用 `--zap` 则会清理应用数据和登录相关文件。
- **Linux** — 安装前请检查上方链接中的 Formula 是否列出本机架构。[配方模板](.github/homebrew/formula.rb.in)按 CPU 选取 x64 或 ARM64 DEB，并核对程序架构。两个架构的可用性和版本可能不同。配方使用 `ar` 和 `tar` 直接解包，APT 不会自动安装 DEB 声明的依赖。启动前请安装 `libwebkit2gtk-4.1-0`、`libgtk-3-0` 和 `libayatana-appindicator3-1` 或发行版对应的等价库。需要保存翻译密钥时，还请检查 [`secret-tool` 和 Secret Service](#linux-翻译密钥)。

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

`install-windows.ps1` 的 `-Destination` 只指定安装目录，不会创建 `ClipAnchor.portable` 标记。需要[制作 Windows 便携版](#windows-便携版打包)或当前平台没有可用安装包时，请从源码构建。升级或替换便携版前，请先备份 `data/` 目录。

## 快速开始

### 环境要求

- Git
- Node.js 与 npm
- Rust 工具链
- Tauri 所需的平台编译依赖
- 在 Windows 上从源码构建所需的[开发工具](#windows-构建工具)
- macOS 原生构建环境或 [Linux 构建依赖](#linux-安装包构建)

#### Windows 构建工具

直接使用成品安装包请参阅[下载与安装](#下载与安装)。以下以 x64 Windows 主机为例，说明如何从源码[构建 Windows 安装包](#windows-安装包构建)。

1. 安装带 npm 的 [Node.js LTS](https://nodejs.org/en/download)。当前锁定的 Vite 支持 Node.js 20.x（从 20.19.0 起）或 22.12.0 及以上版本。通过 [rustup](https://rustup.rs/) 安装 MSVC 版 Rust 稳定工具链。在 x64 主机上，`rustc -vV` 应显示 `host: x86_64-pc-windows-msvc`。
2. 安装 [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)，勾选 **使用 C++ 的桌面开发**（Desktop development with C++）、MSVC x86/x64 工具和 Windows 10 或 11 SDK。已有安装可通过 Visual Studio Installer 的 **修改 → 单个组件** 按目标架构补装工具。
3. 如缺少 [WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/)，请用 Evergreen Bootstrapper 安装。使用 [WiX 打包 MSI](https://v2.tauri.app/distribute/windows-installer/) 时，请确认 Windows“可选功能”已启用 VBScript。Tauri 首次打包时可能需要下载 NSIS 和 WiX。
4. 在构建机上验证安装包时，请将完整版 7-Zip 的安装目录加入 `PATH`，确保 `7z.exe` 能解包 NSIS、MSI（Compound）和 CAB 文件。启用 Windows Script Host 的 JScript 支持，让 `cscript.exe` 通过 Windows Installer COM 接口以只读方式读取 MSI 元数据。直接使用成品安装包的用户可跳过此步骤。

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
```

`git clone` 默认检出仓库的默认分支。安装依赖前，请先检出所需版本对应的分支或标签，再用 `npm run` 核对该版本的 `package.json` 是否包含所需脚本。默认分支或较早的发布版本可能没有下文的 `desktop:build:windows:all` 和 `desktop:build:linux:all` 脚本。

```bash
npm install
npm run desktop:dev
```

所有项目命令都在 ClipAnchor 仓库根目录执行，目录中应同时存在 `package.json` 和 `src-tauri/`。若 npm 报 `Missing script: "clean"` 或找不到 `package.json`，请检查 `pwd` 和 `npm pkg get name`，包名应为 `clipanchor`。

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

此命令构建宿主机架构。macOS 单独构建某一架构时，请选择以下对应命令。

```bash
npm run desktop:build:macos-arm64
npm run desktop:build:macos-x64
```

#### Linux 安装包构建

请在 GNU/Linux 主机上安装 [Node.js LTS](https://nodejs.org/en/download)、npm 和 [Rust 稳定工具链](https://rustup.rs/)。当前锁定的 Vite 支持 Node.js 20.x（从 20.19.0 起）或 22.12.0 及以上版本。以下命令均在仓库根目录执行。

| 目标架构 | Rust 目标 | DEB | RPM | 单架构构建 |
|---|---|---|---|---|
| x64 | `x86_64-unknown-linux-gnu` | `amd64` | `x86_64` | `npm run desktop:build:linux-x64` |
| ARM64 | `aarch64-unknown-linux-gnu` | `arm64` | `aarch64` | `npm run desktop:build:linux-arm64` |

**原生依赖。** 在 Ubuntu 上安装宿主机开发库及两种包型的离线检查工具。其他发行版的软件包名称可能不同，详见 [Tauri 环境要求](https://v2.tauri.app/start/prerequisites/)。

```bash
sudo apt update
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev \
  binutils dpkg tar rpm rpm2cpio cpio
```

检查当前工具链、已安装的 Rust 目标和宿主机原生库。`pkg-config --exists` 检查成功时退出码为 0。

```bash
node -v
npm -v
rustup show active-toolchain
rustc -vV
cargo -V
rustup target list --installed
pkg-config --print-errors --exists glib-2.0 gobject-2.0 'gtk+-3.0 >= 3.24' \
  'webkit2gtk-4.1 >= 2.40' ayatana-appindicator3-0.1 librsvg-2.0 dbus-1
```

原生构建时请选择与宿主机架构匹配的一行。若缺少该 Rust 目标，请执行 `rustup target add`，参数使用表中完整的 Rust 目标名称。执行一次 `npm install --registry=https://registry.npmmirror.com`，再执行表中的单架构构建命令。ARM64 主机可直接构建 ARM64 版。双架构命令需要 x64 主机。

**在 Ubuntu x64 上交叉编译 ARM64。** 首次使用时，以普通用户身份准备交叉编译器和目标库。仅构建本机架构时可跳过。

```bash
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
bash scripts/prepare-linux-arm64.sh
```

[准备脚本](scripts/prepare-linux-arm64.sh)从宿主机配置的 Ubuntu 软件源下载 GNU 交叉工具。脚本使用独立的 APT 索引和 Ubuntu 归档密钥环，从清华大学 Ubuntu Ports 镜像下载与宿主机发行版对应的 ARM64 依赖。工具链和 sysroot 解包到 `.cache/linux-arm64/`，不会修改系统 APT 源、启用外部架构或替换宿主机开发库。仅安装 Rust 目标无法提供这些原生库。

交叉构建时，脚本为 ARM64 目标设置 C 编译器、归档工具和链接器，内置 SQLite 与 AWS-LC 也使用目标工具链。Tauri 先编译，再使用目标架构的 `pkg-config` 路径打包。请勿全局设置交叉编译变量，也不要用 `PKG_CONFIG_ALLOW_CROSS=1` 跳过依赖检查。

准备完成后，若只需在 x64 上构建 ARM64 版，请按上文安装 npm 依赖，再运行 `npm run desktop:build:linux-arm64`。

**双架构构建。** 清理步骤会删除 `node_modules/` 和 `src-tauri/target/`。请先备份 `src-tauri/target/` 下需要保留的开发数据。

```bash
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:linux:all
```

此命令只清理一次、安装一次 npm 依赖，先构建并收集 x64，再构建并收集 ARM64。依赖已就绪时，直接执行 `npm run desktop:build:linux:all` 即可再次构建两个架构，无需清理。任一步失败即停止。ARM64 构建失败时，已完成的 x64 包仍保留在 `release/`。清理步骤保留两个锁文件、`.cache/linux-arm64/` 和 `release/`。

每个架构必须为当前 Cargo 版本新生成一个 DEB 和一个 RPM。[收集脚本](scripts/collect-release.mjs)检查包元数据、文件清单、权限、图标、桌面入口和包内 ELF。缺少 [`secret-tool` 运行时依赖声明](#linux-翻译密钥)的安装包会被拒绝。仅构建和离线检查安装包时，宿主机无需安装 `secret-tool`。包内主程序与 Cargo 原件之间只允许存在 Tauri 写入的包型标记差异。`release/` 可能留有历史文件，请按本轮日志中的 SHA-256 确认[四个产物](#构建产物命名)。

##### Linux 构建排错

| 现象 | 检查方法 |
|---|---|
| npm 提示缺少脚本 | 检查[当前目录](#开发运行)，确认 `package.json` 列出了两个 Linux 架构的构建入口。 |
| `can't find crate for core` | 检查当前 Rust 工具链，用 `rustup target add` 安装缺少的目标。 |
| 找不到 GTK 或 WebKitGTK | 按上方命令检查宿主机模块。交叉编译时按下方命令检查 ARM64 sysroot。WebKitGTK 须提供 `webkit2gtk-4.1.pc`。 |
| 缺少 ARM64 编译器、`Scrt1.o` 或库架构不兼容 | 重新执行准备脚本。按报错中的目标架构检查 `CC`、`CFLAGS`、`RUSTFLAGS` 和库搜索路径是否冲突。 |
| 收集阶段找不到工具 | 确认 `PATH` 中有 `dpkg-deb`、`rpm`、`rpmkeys`、`rpm2cpio`、`cpio`、`ar`、`tar` 和 `readelf`。 |

在仓库根目录检查 ARM64 搜索路径。头文件和库路径应指向 sysroot，若出现 x86_64 库路径，请检查交叉编译配置。

```bash
sysroot="$PWD/.cache/linux-arm64/sysroot"
PKG_CONFIG_PATH= PKG_CONFIG_SYSROOT_DIR="$sysroot" PKG_CONFIG_FDO_SYSROOT_RULES=1 \
  PKG_CONFIG_LIBDIR="$sysroot/usr/lib/aarch64-linux-gnu/pkgconfig:$sysroot/usr/share/pkgconfig" \
  pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1 ayatana-appindicator3-0.1 librsvg-2.0 dbus-1
```

##### Linux 便携版打包

先构建所需架构，再在下次清理前执行对应的打包命令。以下命令分别只读取 `src-tauri/target/<target-triple>/release/` 下对应目标的产物。

```bash
sh scripts/package-portable.sh --target x86_64-unknown-linux-gnu
sh scripts/package-portable.sh --target aarch64-unknown-linux-gnu
```

输出目录分别为 `release/portable/ClipAnchor_Linux_x64/` 和 `release/portable/ClipAnchor_Linux_arm64/`。若使用 `npm run desktop:build` 构建本机架构，请执行不带目标的 `sh scripts/package-portable.sh`，从 `src-tauri/target/release/` 打包到 `portable/ClipAnchor/`。

打包脚本核对主程序和随附 `.so` 库的架构，复制已有资源并新建空的 `data/` 目录。目标系统仍需提供 [Linux 桌面运行库](#linux-安装包)，持久保存翻译密钥还需要 [`secret-tool` 和 Secret Service](#linux-翻译密钥)。脚本拒绝覆盖已有目录。需要指定新目录时，可执行 `sh scripts/package-portable.sh --target aarch64-unknown-linux-gnu release/portable/arm64-next`。

#### Windows 安装包构建

先安装 [Windows 构建工具](#windows-构建工具)，再在仓库根目录用 `cmd.exe` 执行以下命令，默认构建 x64 和 ARM64。

```cmd
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:windows:all
```

脚本先构建并收集 x64 产物，再构建 ARM64，共生成[六个安装包](#构建产物命名)，均写入 `release/`。每个架构包含一个可选择英语或简体中文的 NSIS EXE 和两个 MSI（`en-US`、`zh-CN`）。

[收集脚本](scripts/collect-release.mjs)按架构核对三个安装包内主程序的 PE 架构是否与独立的 `clipanchor.exe` 一致，并检查各 MSI 的平台、版本和语言。三个暂存副本的 SHA-256 均与各自原件一致后，脚本才将该架构的安装包移入 `release/`。

默认构建完成后，可用 `npm run desktop:build:windows-x86` 追加三个 x86 安装包。若要从头构建全部九个安装包，直接使用以下命令，只清理一次、安装一次依赖。

```cmd
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:windows:all && npm run desktop:build:windows-x86
```

任一步失败，构建即停止。`clean` 会删除 `node_modules/` 和 `src-tauri/target/`，保留 `release/`。默认构建会保留其中已有的 x86 安装包。请按本轮日志中 `release/<文件名> SHA-256 <摘要>` 记录的文件名和摘要识别新生成的安装包。

已安装依赖时，可直接执行以下任一单架构命令，无需重复清理。只构建本机架构时使用 `npm run desktop:build`。

```cmd
npm run desktop:build:windows-x64
npm run desktop:build:windows-x86
npm run desktop:build:windows-arm64
```

##### Windows 便携版打包

依赖就绪后，在仓库根目录用 `cmd.exe` 依次执行以下命令，先构建本机架构，再打包便携版。

```cmd
npm run desktop:build
node scripts/package-portable.mjs
```

便携打包脚本在 Windows 上只读取 `src-tauri/target/release/`。`--target` 仅适用于 Linux，无法直接使用 `desktop:build:windows:all` 或单架构脚本 `desktop:build:windows-*` 的分目标目录。双架构构建不会自动生成便携目录。

默认输出目录 `portable/ClipAnchor/` 包含 `clipanchor.exe`、空标记文件 `ClipAnchor.portable` 和空目录 `data/`。构建产物中如有 `resources/` 或 DLL，也会一并复制。脚本拒绝覆盖已有目录，可用 `node scripts/package-portable.mjs portable/ClipAnchor-next` 指定新目录。

迁移时请先完全退出 ClipAnchor，再整体移动便携目录，保留主程序、标记文件、[数据目录](#数据位置)、资源和 DLL。

##### Windows 构建常见问题

先确认失败的目标架构，再看对应构建脚本的最终错误。如果 `aws-lc-sys` 先报告 `stdalign_check.c` 或 `D9025` 警告，随后因 `NASM command not found!` 退出，请先解决 NASM 问题。

| 报错 | 处理方法 |
| --- | --- |
| `requires nasm.exe` 或 `NASM command not found` | 安装 [NASM](#windows-构建工具)，或使用已安装的 `nasm.exe` 完整路径加 `-version` 确认其可用，再重试 x86 构建。 |
| `requires clang-cl` | 构建 ARM64 时，安装 [Clang 组件](#windows-构建工具)或 Windows 版 [LLVM](https://github.com/llvm/llvm-project/releases)。 |
| `link.exe not found` 或找不到 `kernel32.lib` | 在 Visual Studio Installer 中检查目标架构的 MSVC 和 Windows SDK。在对应架构的开发人员命令提示符中执行 `where cl` 和 `where link`。普通命令提示符可能找不到已安装的工具。 |
| `can't find crate for core` | 用 `rustup show active-toolchain` 确认当前工具链，再用 `rustup target add` 补装缺少的 [Rust 目标](#windows-构建工具)。 |
| `failed to run light.exe` | 查看前面的 WiX 报错，检查 WiX 是否下载成功，并在 Windows“可选功能”中启用 VBScript。 |
| 找不到 `7z.exe` 或解包失败 | 在 `cmd.exe` 中执行 `where 7z.exe`，确认 `PATH` 指向支持 NSIS、Compound 和 CAB 的完整版 7-Zip。 |
| `cscript.exe` 或 JScript 执行失败 | 执行 `where cscript.exe`，确认 Windows Script Host 可运行 JScript 并通过 COM 访问 Windows Installer。 |
| `Unexpected MSI metadata` | 将报错中的 `Template` 平台与目标架构核对（`Intel` 表示 x86），将 `ProductVersion` 与 Cargo 版本核对，将 `ProductLanguage` 与文件名中的语言核对（`en-US` 为 1033，`zh-CN` 为 2052）。 |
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
6. 开启自启动后，下次登录系统时 ClipAnchor 会进入后台轻量模式。要恢复主窗口，请在托盘菜单中选择 **显示 ClipAnchor**，或在支持的桌面环境中用鼠标左键单击托盘图标。Windows 与 macOS 也可使用已配置的快捷键。

**检索与复制**　Windows 和 macOS 上，用全局主窗口快捷键唤回「剪贴板」或「收藏夹」时，搜索框会选中原搜索词，保留筛选和勾选。按 ↑ 或 ↓ 定位，按回车复制。设置输入和打开的对话框会保留焦点。默认的「智能处理」仅在通过全局快捷键唤起后成功复制时收起主窗口。也可在「复制后主窗口」中选择「始终保持」或「始终收起」。该设置同样适用于双击记录和点击复制按钮。

**macOS 关窗与退出**　点红键或在主窗口按 ⌘W 会收起窗口，后台服务继续运行。按 ⌘Q 或从侧栏、托盘选择退出可结束程序。「Dock 图标」默认「始终显示」，也可选「关闭主窗口后隐藏」或「始终隐藏」。最小化不算关窗。图标隐藏时，可通过菜单栏状态图标或全局快捷键唤回主窗口。

**自动进入 Lite**　在「设置 → 尺寸与时间」中开启此项后，主窗口连续失焦 5 分钟会进入轻量模式，延时可调为 1–180 分钟。此项默认关闭。重新聚焦或关窗会取消计时，编辑文本或有未保存的设置输入时不会自动进入。Lite 期间 macOS 暂时隐藏 Dock 图标，重新打开主窗口后按原偏好显示。

### Windows 与 macOS 快捷键入

**保存和整理片段**　在「收藏夹」中对文本记录选择「存为片段」。片段可独立编辑，原收藏保持不变。也可以在「快捷键入」页选择「新建片段」。清空搜索框后，拖动片段即可调整顺序。

前 10 位是「浮窗片段」。满 10 条后，新片段排在第 11 位，显示在「更多片段」的最前面。选择「移入面板」可将片段放到第 10 位，原第 10 条会移到「更多片段」中保留。

**粘贴到其他应用**　将光标放入可编辑的文本框，按快捷键入的组合键。浮窗最多显示历史中最近的 2 条文本和 10 条常用片段。单击一项即可粘贴，也可以按 ↑ 或 ↓ 选择，再按回车粘贴。按 Esc、再次按同一快捷键或切换到其他窗口即可取消。

粘贴后，所选文本仍保留在剪贴板中。原输入框不可用或写入剪贴板失败时，浮窗会分别提示原因。如果提示已复制但粘贴失败，可以手动粘贴。

**设置默认选中项**　设置中的「浮窗默认选中」共有 11 项，可选「最近复制的文本」或常用片段第 1 至 10 位，初始为「常用片段第 1 位」。位置按当前排序计算。如果指定位置暂无片段，本次暂选第 1 条。所选分组为空时，改选另一组的第 1 条。两种情况都会保留原偏好。

设置页的下拉列表会根据可用空间向上或向下展开。可滚动查看更多选项，也可按 ↑ 或 ↓ 移动，按回车确认，按 Esc 取消。

**历史导入与导出**　JSON 和 CSV 历史导出文件不包含独立保存的片段及其排序。导入历史记录不会更改现有片段。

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

在设置中点击 **打开语言目录**，进入[当前数据目录](#数据位置)下的 `locales/`。将完成的 JSON 文件复制到这里，再返回设置点击 **刷新语言文件**。ClipAnchor 会立即重新扫描该目录，无需重启。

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
- 如果语言未显示，请在设置中点击 **打开语言目录**，确认文件位于当前使用的 `locales/` 目录。检查文件名是否由有效语言标签和 `.json` 扩展名组成，以及 JSON 格式是否正确。
- 修改文件后，请在设置中点击 **刷新语言文件**。
- 界面出现英文回退通常表示某些键缺失；
- 占位符显示异常通常表示原始 `{...}` 占位符被修改或删除。

## 数据位置

请在完全退出 ClipAnchor 后备份整个活动数据目录。便携布局使用可执行文件同级的 `data/`。Homebrew 安装的数据保存在软件包外。

- Windows 便携包会在 `clipanchor.exe` 同级自动创建空文件 `ClipAnchor.portable`。有此标记时，ClipAnchor 始终使用同级的 `data/`，并在原目录更新。没有标记时，即使同级已有 `data/`，也使用安装版的数据目录 `%LOCALAPPDATA%\ClipAnchor\data`。ClipAnchor 不会查找、迁移或删除旧数据目录。
- macOS 使用 `~/Library/Application Support/ClipAnchor`。
- Linux 显式指定便携模式（`--portable` 或 `CLIPANCHOR_PORTABLE=1`）时使用程序同级的 `data/`。否则优先使用非空的 `CLIPANCHOR_DATA_DIR`，其次使用可写的同级 `data/`，最后使用 `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`。Homebrew 启动脚本默认将 `CLIPANCHOR_DATA_DIR` 设为该用户目录，并保留已有的显式设置。

下图展示数据目录中的内容。

```text
data/
├── clipanchor.db
├── settings.json
├── locales/
├── resources/
├── exports/        # 历史记录导出到系统保存对话框中选定的位置。
├── webview2/       # 仅 Windows，位于当前使用的数据目录中。
├── updates/
└── logs/
    ├── clipanchor.log
    └── clipanchor-*.log
```

日志会在当前文件过大时自动轮转。设置 → 日志管理中提供日志占用、保留天数、打开日志目录、刷新和清理入口。

迁移便携版时，请复制整个便携目录，保留程序和同级的 `data/`，Windows 上还须保留 `ClipAnchor.portable` 标记文件。替换前请先备份整个目录。Git 会忽略本仓库中默认的 `portable/` 和 `release/portable/` 目录。自定义输出目录及其中的数据也请勿提交。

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

- Windows 首次安装时，`install-windows.ps1` 按系统原生架构选包。应用内更新按正在运行的应用架构（x64、ARM64 或 x86）选择 NSIS EXE。缺少对应 EXE 时不切换架构，也不改用 MSI。安装版传入 `/S`，便携版传入 `/S /NS /D=<原目录>` 以原地更新。NSIS 升级后如果仍有旧 WiX 安装项，请勿直接卸载该项，以免删除便携目录内的文件。
- macOS 选择对应架构的 DMG，替换前验证暂存应用的完整签名。旧应用包内遗留的数据会备份到 `~/Library/Application Support/ClipAnchor/legacy-bundle-data-<本次安装编号>`。
- Linux 系统包更新要求运行中的程序架构（x64 或 ARM64）、Tauri 的 DEB/RPM 标记、发行版 `ID` 或 `ID_LIKE` 和已安装的 `clip-anchor` 软件包记录一致。ClipAnchor 解析主程序真实路径，并通过 `dpkg-query` 或 `rpm` 核对归属。归属不明或缺少对应资产时停止自动更新，不切换架构或包型。便携版请手动更新。
- Homebrew 用户请使用上表的升级命令。应用通过 Caskroom 中的应用链接或 Linux Cellar 路径识别受管理的副本，识别后会跳过安装包下载。

**从 1.0.2 升级**。该版本客户端仍依赖独立校验文件。首次升级到不附带该文件的版本时，请使用 Homebrew 或手动安装对应安装包。此后新客户端会直接使用 GitHub 提供的摘要。

安装包缓存在[活动数据目录](#数据位置)下的 `updates/` 中。复用完整安装包前，应用会核对资产 URL 指纹、预期大小和 SHA-256。复用有效缓存时保留旧安装包。下载新包时，应用只通过 HTTPS 访问指定的 GitHub 主机，先写入同目录临时文件，校验通过并重命名后才清理旧安装包。清理失败仅产生警告，不阻止更新。

点击 **立即更新** 时，若安装包路径超出该 `updates/` 目录或与下载记录不符，应用将拒绝安装。在支持自动安装的平台上，独立助手会执行替换并重启应用。

Linux 端会在 **立即更新** 时重新核对安装渠道、缓存文件名、校验收据、SHA-256 及软件包名称、版本和架构。用户确认后，安装助手再次校验暂存副本，仅通过 `pkexec` 提权执行 `dpkg` 或 `rpm`。助手以当前桌面用户身份重启 ClipAnchor，并等待目标程序确认启动。若缺少 `pkexec`，ClipAnchor 会请求 `xdg-open` 打开已校验的安装包并保持运行，请手动完成安装和重启。

安装助手不会下载缺失的依赖。从旧版 Linux 系统包升级前，请先检查 [`secret-tool`](#linux-翻译密钥)。若缺少依赖，请使用 [APT 或 DNF](#linux-安装包) 安装已校验且架构、包型均与当前安装一致的软件包。

## 项目结构

| 路径 | 作用 |
|---|---|
| `src/index.html` | 主应用的 Vite 入口。构建后输出 `dist/index.html`，供 Tauri 主窗口和弹窗加载。 |
| `src/` | React 前端，包括主界面、剪贴板与收藏夹、快捷键入页、设置页、剪贴板弹窗、快捷键入浮窗、macOS 授权引导、接口封装、多语言、Hooks 和全局样式。 |
| `src/locales/` | 内置英文与简体中文界面文案。 |
| `src-tauri/` | Rust/Tauri 后端，包括剪贴板监听、数据库、托盘、自启动、快捷键、单实例、更新和窗口控制。产品版本只写在 `src-tauri/Cargo.toml`；安装包继承该版本，npm 包版本也从这里同步。 |
| `data/` | 便携运行数据目录，用于保存数据库、设置、语言包、资源、更新包和日志。历史记录的导出位置可在系统保存对话框中另选。 |
| `docs/index.html` | 独立官网页面，用于 GitHub Pages 或静态托管，不参与桌面应用运行。 |
| `docs/i18n/` | 可公开发布的扩展语言包说明与 JSON 模板。 |
| `scripts/` | 开发、校验、清理、构建产物收集和便携包打包脚本。 |
| `.cache/linux-arm64/` | 本地 APT 元数据、GNU 交叉工具链和 ARM64 sysroot。 |
| `portable/` | 未显式指定目标时的便携版默认输出目录。 |
| `release/` | 收集的安装包和 macOS 独立应用副本。按架构打包的 Linux 便携版位于 `release/portable/`。 |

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
ClipAnchor_Linux_arm64.deb
ClipAnchor_Linux_arm64.rpm
```

实际输出取决于当前操作系统、CPU 架构和已安装的 Tauri 打包工具链。

### 发布到 Homebrew

1. 确认 `src-tauri/Cargo.toml` 的 `[package].version`，从同一提交构建各平台安装包，检查 macOS 签名结果。清理脚本保留 `release/`，请只选取本次构建的安装包。
2. 创建与 Cargo 版本一致的 `release-vX.Y.Z` 草稿。上传两种架构的 macOS DMG，并为每个发布的 Linux 架构上传 DEB 和 RPM。每个发布的 Windows 架构（默认 x64 和 ARM64，可选 x86）分别上传一个 NSIS EXE 和两个语言版本的 MSI。请勿上传本地应用副本或便携数据目录，无需另行生成校验文件。
3. 确认每个 [GitHub 发布资产](https://docs.github.com/en/rest/releases/assets) 的状态为 `uploaded`，摘要为 `sha256:` 加 64 位十六进制值。正式版不要勾选 **Set as a pre-release**。预发布版使用 `pre-release-vX.Y.Z` 并勾选该选项。
4. 发布后查看 [Homebrew 工作流](.github/workflows/homebrew.yml)。工作流会核对发布标签与 Cargo 版本。两个 DMG 齐备才能更新 Cask。Linux Formula 按架构独立记录 DEB 的版本、URL 和 SHA-256。ARM64 缺包或上传未完成时保留其原有记录，首次发布缺包则暂不提供该架构。x64 配方条目和 macOS Cask 仍可更新。同名资产重复、已上传目标的 URL 异常或摘要无效，都会在写入任何配方前中止同步。

工作流以 `contents: read` 读取 ClipAnchor。现有 `HOMEBREW_TAP_TOKEN` 仅需对 `SELFEMO/homebrew-tap` 具有 **Contents → Read and write** 权限。工作流使用本仓库的[模板](.github/homebrew/)，只向 Tap 的 `main` 推送有变化的 ClipAnchor 配方。根目录旧配方继续冻结，等待安装与迁移验收。

**手动补同步**。补齐资产或处理推送冲突后，打开 [Publish ClipAnchor to Homebrew](https://github.com/SELFEMO/ClipAnchor/actions/workflows/homebrew.yml)，选择 **Run workflow** 和 `main` 分支，在 `release_tag` 填写原标签，例如 `release-v1.0.2`。工作流使用当前同步逻辑和原标签的 Cargo 版本，分别为 Cask 和每个 Linux 架构跳过旧版本，内容不变时不提交。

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
- 翻译凭据分别使用 Windows DPAPI、macOS Keychain 或 [Linux Secret Service](#linux-翻译密钥)。ClipAnchor 在安全写入密钥后会读回并校验，验证成功后才清理旧凭据文件。界面会区分仅本次会话有效、保存结果未能验证和旧凭据清理未完成。普通设置和弹窗事件不包含密钥。
- JSON/CSV 历史导出保存元数据与资源路径，不内嵌跨设备图片备份。导入先验证全部记录及资源，再提交整个批次。
- 自动安装前必须核对目标安装包的 GitHub SHA-256 摘要。摘要缺失、无效或下载内容不匹配时停止安装，并提供该版本的发布页。
