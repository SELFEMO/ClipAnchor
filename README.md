<p align="center">
  <img src="src-tauri/icons/128x128.png" alt="ClipAnchor logo" width="128" />
</p>

<h1 align="center">ClipAnchor · 剪贴锚</h1>

<p align="center">
  A portable, quiet, pinnable clipboard workspace for modern desktops
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

## Overview

ClipAnchor is a cross-platform clipboard pinning tool built with Rust, Tauri, and React. It monitors copied text, images, and files in the background, turns them into compact desktop popups, and saves non-sensitive content into local history. Important items can be favorited, pinned again, copied back to the clipboard, searched, and managed from the history list.

**v2.1.0 is in development and has not been released.** It adds **Quick Entry** on Windows and macOS so you can paste recently copied text or a saved snippet into the field where you’re typing. The latest stable release, [release-v2.1.0](https://github.com/SELFEMO/ClipAnchor/releases/tag/release-v2.1.0), does not include Quick Entry.

ClipAnchor is designed to stay **portable** and **quiet**. Portable layouts keep a `data/` folder beside the executable. Homebrew installations use a separate [user data folder](#data-location). When launched at system startup, ClipAnchor enters Lite mode by default: no main window is shown, while the tray icon, clipboard monitor, and database service keep running silently.

> This project is still undergoing continuous development. Before downloading, installing, or upgrading, we recommend that you read the release notes and back up your important data.

## AI development notice

This project was implemented with AI-assisted programming.

Before public release or production use, review the code, test every target platform, verify clipboard capture, popup, history, autostart, installer, and update behavior with your own sample set, and confirm all third-party binary licenses.

## Current Verification Status

**v2.1.0** — The local release build succeeded on Apple Silicon (ARM64). The standalone app and the app inside the DMG passed strict signature checks. First launch, permissions and Quick Entry after installation still need testing. Windows, Linux and Intel Mac testing is pending.

### v2.0.1 and earlier builds

Both multi-architecture builds succeeded for the v2.0.1 development version. `npm run desktop:build:windows:all` produced six installers and `npm run desktop:build:linux:all` produced four packages.

| Platform | Architecture | Build and packaging | Runtime and upgrades |
|---|---|---|---|
| Windows | x64 | This run produced one NSIS EXE and two MSIs (`en-US` and `zh-CN`). | Earlier smoke tests passed for desktop startup, the tray, clipboard, history, updates and CLI. |
| Windows | ARM64 | This run produced one NSIS EXE and two MSIs (`en-US` and `zh-CN`). An earlier native build passed offline installer integrity checks. | Testing on Windows ARM64 hardware is pending. |
| Windows | x86 | An earlier native build produced installers that passed offline integrity checks. This run skipped x86. | Installation, runtime, upgrades and removal on x86 hardware are pending. |
| Linux | x64 | This run produced a DEB and an RPM. An earlier native build succeeded on Ubuntu x64. | Earlier Ubuntu x64 smoke tests covered startup, the tray, clipboard, history, Lite-mode autostart and core settings. |
| Linux | ARM64 | This run produced a DEB and an RPM. An earlier build cross-compiled and linked successfully on Ubuntu x64. | Testing on Linux ARM64 hardware is pending. |
| macOS | ARM64 | Local APP and DMG builds succeeded. | Earlier APP/DMG runtime smoke tests passed on Apple Silicon. |
| macOS | x64 | Local APP and DMG builds succeeded. `release-v1.0.2` included the Intel DMG. | Testing on an Intel Mac is pending. |

All four locally rebuilt v2.0.1 Linux packages passed offline checks for integrity, ELF architecture and the required `secret-tool` dependency. Both portable directories passed earlier integrity and architecture checks. See [Linux desktop notes](#linux-desktop-notes) for shortcut and window placement limits.

Installation, desktop use, in-app upgrades and removal still need testing on each target for these builds. Installation through the Homebrew tap also needs verification on macOS and Linux.

This table is a compact release checklist. Re-test long-running background behavior, autostart Lite mode, installer handoff, and update delivery before publishing a new build.

## Features

| Area | Capability |
|---|---|
| Pinned popups | Copied items appear in independent desktop popups with Pin, Copy, Unpin, auto-destroy, drag, and smart stacking. |
| Clipboard types | Supports text, images, files, and mixed clipboard content. |
| Lite mode | Startup launch runs silently without showing the main window; the UI can be restored from the tray, or from a shortcut on supported platforms. |
| Single instance | Relaunching ClipAnchor activates and foregrounds the existing main window instead of leaving another long-running process. |
| History | Local SQLite history with search, type filters, text editing, single delete, batch delete, and pin-from-history. |
| Favorites | Favorite items are shown separately and remain in normal history; normal cleanup keeps them by default. |
| Quick Entry | Press **Ctrl+Alt+J** on Windows or **Control+Option+J** on macOS by default. Quick Entry only pastes into editable, non-password text fields and skips recording its own clipboard writes in history. |
| Privacy filter | Off by default. Light checks copied text and file paths and skips potentially sensitive content. |
| Shortcuts | Global actions for Quick Entry, the pin service, history service, main window, Lite mode, and theme on Windows and macOS; the setting is hidden on Linux. |
| Data tools | Import/export JSON or metadata-complete CSV history, clean records by age, show the database location, and manage rotated runtime logs. |
| Appearance | Dark, light, and system themes, UI scale, popup scale, transient scrollbars, and animation controls. |
| Localization | Built-in English and Simplified Chinese, plus local extension language packs with incremental updates. |
| Local data | History, settings, resources, language packs, updates and logs share one data directory. Choose where to save history exports in the system Save dialog. |

## Download and installation

Download the installer from [GitHub Releases](https://github.com/SELFEMO/ClipAnchor/releases). For Windows, choose the matching x64, ARM64 or x86 installer from the assets available in that release. For Linux, select the [CPU architecture and package format](#linux-packages). macOS has separate Apple Silicon and Intel DMGs.

1. Open the latest stable `release-vX.Y.Z` release.
2. Download an asset that matches the operating system and CPU architecture.
3. Install the package. On macOS, drag **ClipAnchor** to **Applications** in the DMG, wait for the copy to finish, eject the disk image and open the installed app.
4. Start ClipAnchor and configure privacy filtering, appearance, language, cleanup behavior, and shortcuts where supported.

### Linux packages

ClipAnchor targets GNU/Linux with glibc. Run `uname -m` on the destination machine. Choose **x64** for `x86_64` or **ARM64** for `aarch64`. Check any suggestion on the [download page](https://selfemo.github.io/ClipAnchor/#download) against this result. If the CPU is unknown, select it manually. Choose DEB or RPM for your distribution and keep the same format when upgrading.

Use a file listed in the selected release. For example, the Linux assets in [release-v1.0.2](https://github.com/SELFEMO/ClipAnchor/releases/tag/release-v1.0.2) are x64 only. If your combination is missing, [build from source](#build-linux-installers) or wait for a matching asset.

From the download directory, run `sha256sum ./ClipAnchor_Linux_x64.deb` with your actual filename. Compare the full result with the GitHub SHA-256 for that file. Stop if the digest is missing or differs. Quit ClipAnchor and back up the [active data folder](#data-location) before upgrading or removing it.

| Package manager | Install on x64 | Install on ARM64 | Uninstall |
|---|---|---|---|
| [APT](https://ubuntu.com/server/docs/how-to/software/package-management/) | `sudo apt install ./ClipAnchor_Linux_x64.deb` | `sudo apt install ./ClipAnchor_Linux_arm64.deb` | `sudo apt remove clip-anchor` |
| [DNF](https://dnf.readthedocs.io/en/latest/command_ref.html) | `sudo dnf install ./ClipAnchor_Linux_x64.rpm` | `sudo dnf install ./ClipAnchor_Linux_arm64.rpm` | `sudo dnf remove clip-anchor` |

Both packages install `/usr/bin/clipanchor` under the package name `clip-anchor`. Use one channel at a time and keep the package manager’s dependency and signature checks enabled. The desktop requires GTK 3, WebKitGTK 4.1 and Ayatana AppIndicator. Package names vary by distribution.

**Compatibility.** Both v2.0.1 executables built on Ubuntu 26.04.1 LTS (glibc 2.43) require the `GLIBC_2.39` symbol version. Older systems may fail to load them. No minimum distribution release has been verified. For older systems, follow [Tauri’s guidance on choosing a build environment](https://v2.tauri.app/distribute/debian/).

#### Translation keys on Linux

To save translation API keys across sessions, ClipAnchor uses [`secret-tool`](https://manpages.ubuntu.com/manpages/resolute/man1/secret-tool.1.html) and an unlocked keyring available through Secret Service in your desktop session. On both x64 and ARM64, the rebuilt DEBs declare `libsecret-tools` in `Depends` and the RPMs declare `/usr/bin/secret-tool` in `Requires`. APT and DNF can resolve these dependencies from enabled repositories.

If an earlier build shows “Stored credentials are unavailable”, start with the first two checks below. Keep your settings and keyring intact.

| Warning | What to do |
|---|---|
| `secret-tool` missing or unable to start | Run `command -v secret-tool` and check that the file is executable. If missing, run `sudo apt install libsecret-tools` on Debian or Ubuntu. On systems with DNF, use [`dnf provides /usr/bin/secret-tool`](https://dnf.readthedocs.io/en/latest/command_ref.html#provides-command) and install the matching package. Restart ClipAnchor. |
| Secret Service unavailable, keyring locked or request timed out | Check the keyring service in your desktop session, respond to any unlock prompt and restart ClipAnchor. If the app reports session-only changes, enter the key again after access is restored. |
| Credentials unreadable or damaged, or save verification failed | Keep the original data. Check access to the keyring and the [active data folder](#data-location) before retrying. A failed verification leaves the save result uncertain. |
| Cleanup incomplete | ClipAnchor verified the saved keys, but old credential files may remain. Protect those files and keep them out of logs and support requests. |

### First launch on macOS

New builds use Ad-hoc signing. They have no Developer ID signature or Apple notarization. The Cask preserves quarantine.

- **Developer cannot be verified.** If you trust the source and have verified the download, try opening ClipAnchor. If macOS offers **Open Anyway** for ClipAnchor under **System Settings → Privacy & Security**, follow [Apple’s instructions](https://support.apple.com/en-us/102445).
- **App is damaged.** Stop and check the CPU architecture and the DMG’s SHA-256 against the digest for that exact GitHub asset. Check the installed bundle with `codesign --verify --deep --strict --verbose=2 "/Applications/ClipAnchor.app"`. A modified resource or invalid nested signature can cause this alert. If verification fails, download a fresh copy or report the release.

### Quick Entry permissions on macOS

Quick Entry needs permission to find the active text field and paste the text you select. Choose **Open permission guide** in **Settings** or on the **Quick Entry** page when prompted. The guide opens the appropriate pane in System Settings. This permission is separate from Gatekeeper’s first-launch check and cannot resolve an “App is damaged” alert.

- **Before macOS 27** — Open **Accessibility**. On **macOS 27.0–27.2**, use **Device Control and Data Access** instead. In either pane, enable ClipAnchor in the list. If it’s missing, drag the app icon from the guide to the list, or click **+** and select the running copy of ClipAnchor.app.
- **macOS 27.3 and later** — In **System & App Protection Override**, click **+** and select ClipAnchor from recent requests. If it’s missing, use **Choose App…** to select the running copy. Select only the apps you want to paste into and confirm.

Use **Show in Finder** to locate the running copy. When running a development executable outside an app bundle, the guide omits the drag icon and reveals the executable in Finder. Approve the request for that process. Once the guide detects access, try the displayed shortcut in an app you authorized. If the text was only copied, press **⌘V** to paste.

### Homebrew

<a href="https://github.com/SELFEMO/homebrew-tap"><img src="docs/assets/selfemo-brew-tap.svg" width="56" height="56" alt="SELFEMO Homebrew Tap"></a>

[SELFEMO Homebrew Tap](https://github.com/SELFEMO/homebrew-tap) distributes stable ClipAnchor releases. Review the [macOS Cask](https://github.com/SELFEMO/homebrew-tap/blob/main/Casks/clipanchor.rb) or [Linux Formula](https://github.com/SELFEMO/homebrew-tap/blob/main/Formula/clipanchor.rb) before installing.

| Task | macOS · Apple Silicon / Intel | Linux · x64 / ARM64 (when listed) |
|---|---|---|
| Install | `brew install --cask selfemo/tap/clipanchor` | `brew install --formula selfemo/tap/clipanchor` |
| Upgrade | `brew upgrade --cask selfemo/tap/clipanchor` | `brew upgrade --formula selfemo/tap/clipanchor` |
| Uninstall | `brew uninstall --cask selfemo/tap/clipanchor` | `brew uninstall --formula selfemo/tap/clipanchor` |

You can register the tap first with `brew tap selfemo/tap`. Installing by full name trusts just that item. To grant [explicit trust](https://docs.brew.sh/Tap-Trust), use `brew trust --cask selfemo/tap/clipanchor` on macOS or `brew trust --formula selfemo/tap/clipanchor` on Linux.

- **macOS** — Intel support requires a Cask that lists both architectures. If the tap still lists only ARM64, use the Intel DMG. A normal uninstall keeps user data. `--zap` also removes the app’s data and login files.
- **Linux** — Check the linked Formula for your CPU before installing. The [Formula template](.github/homebrew/formula.rb.in) selects the matching x64 or ARM64 DEB and verifies the executable’s architecture. Availability and version can differ by CPU. The Formula unpacks the DEB directly with `ar` and `tar`, so APT does not install its dependencies. Install `libwebkit2gtk-4.1-0`, `libgtk-3-0` and `libayatana-appindicator3-1` or their distribution equivalents before launching. To save translation keys, also check [`secret-tool` and Secret Service](#translation-keys-on-linux).

#### Moving from selfemo/clipanchor

Quit ClipAnchor completely and back up the active data folder. On macOS this is `~/Library/Application Support/ClipAnchor`. On Linux keep the same `CLIPANCHOR_DATA_DIR` or its default `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`.

1. Run `brew uninstall --cask selfemo/clipanchor/clipanchor` on macOS or `brew uninstall --formula selfemo/clipanchor/clipanchor` on Linux. **Do not use `--zap`**. It removes macOS data and login helper files.
2. Run `brew untap selfemo/clipanchor`, then use the install command above.
3. Open ClipAnchor and check history, settings, language packs, resources and launch at login.

### Windows

For a first install, the [Windows installer script](scripts/install-windows.ps1) selects the NSIS EXE for the native Windows architecture from the highest stable version. It verifies the download against the asset’s GitHub SHA-256 digest before installing silently into your chosen directory. It stops if lookup or verification fails.

Run the local script from the repository root in PowerShell or Command Prompt. The script on `main` may differ.

```powershell
.\scripts\install-windows.ps1 -Destination 'D:\ClipAnchor'
```

```cmd
powershell -NoProfile -File .\scripts\install-windows.ps1 -Destination D:\ClipAnchor
```

Omit `-Package` for automatic selection. If supplied, it must exactly match the native architecture’s filename, such as `-Package 'ClipAnchor_Windows_arm64.exe'` on ARM64. If the EXE is missing, the script stops without switching architectures or using an MSI. Localized MSIs are available for manual installation.

Setting `-Destination` in `install-windows.ps1` only selects the installation directory. It does not create the `ClipAnchor.portable` marker. To make a [Windows portable copy](#package-a-windows-portable-directory) or if no compatible installer is available, build from source. Back up `data/` before upgrading or replacing a portable copy.

## Quick start

### Requirements

- Git
- Node.js and npm
- Rust toolchain
- Platform-specific dependencies required by Tauri
- [Windows build tools](#windows-build-tools) for building from source on Windows
- The native macOS build environment or the [Linux build dependencies](#build-linux-installers)

#### Windows build tools

To use a prebuilt installer, see [Download and installation](#download-and-installation). The following steps cover [building Windows installers](#build-windows-installers) from source on an x64 Windows host.

1. Install [Node.js LTS](https://nodejs.org/en/download) with npm. The locked Vite version supports Node.js 20.x from 20.19.0, or 22.12.0 and later. Use [rustup](https://rustup.rs/) to install stable Rust for MSVC. On x64, `rustc -vV` should report `host: x86_64-pc-windows-msvc`.
2. Install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with **Desktop development with C++**, the MSVC x86/x64 tools and a Windows 10 or 11 SDK. To add target-specific tools later, open **Modify → Individual components** in Visual Studio Installer.
3. If the [WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) is missing, install it with the Evergreen Bootstrapper. For [WiX MSI packaging](https://v2.tauri.app/distribute/windows-installer/), check that VBScript is enabled in Windows Optional Features. Tauri may download NSIS and WiX on first use.
4. For installer verification on the build host, add the full 7-Zip installation to `PATH` so `7z.exe` can extract NSIS, MSI (Compound) and CAB files. Enable JScript in Windows Script Host so `cscript.exe` can read MSI metadata through the Windows Installer COM interface in read-only mode. Users of prebuilt packages can skip this step.

| Architecture | Rust target | Native tools, including [AWS-LC requirements](https://aws.github.io/aws-lc-rs/requirements/windows) |
| --- | --- | --- |
| x64 | `x86_64-pc-windows-msvc` | MSVC x64. NASM is optional because the current rustls configuration allows prebuilt NASM objects on x64. |
| x86 | `i686-pc-windows-msvc` | MSVC x86 and [NASM](https://www.nasm.us/). |
| ARM64 | `aarch64-pc-windows-msvc` | MSVC ARM64 build tools and `clang-cl`. In Visual Studio Installer, select **C++ Clang Compiler for Windows** and optionally **MSBuild support for LLVM (clang-cl) toolset**. |

For the default x64 and ARM64 build, run this in Command Prompt (`cmd.exe`) at the repository root. Neither `i686` nor NASM is required. For a single architecture, install only its target and tools.

```cmd
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
```

Only the optional x86 build requires these additional tools.

```cmd
rustup target add i686-pc-windows-msvc
winget install --id NASM.NASM --exact --source winget
```

Check the installed toolchain and targets.

```cmd
node -v
npm -v
rustup show active-toolchain
rustc -vV
cargo -V
rustup target list --installed
```

The build script respects explicit compiler settings and the current `PATH`. If a tool is missing from the terminal, it checks the saved Windows user and system paths, common NASM and LLVM installation directories (including versioned LLVM folders), and Visual Studio’s `clang-cl` directories. It adds the tool’s directory only to the build subprocesses. You can retry in the same terminal without editing `PATH`. See [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

### Development

```bash
git clone https://github.com/SELFEMO/ClipAnchor.git
cd ClipAnchor
```

`git clone` checks out the default branch. Before installing dependencies, check out the branch or tag for the version you want. Run `npm run` to confirm that its `package.json` lists the scripts you need. The default branch and older releases may lack the `desktop:build:windows:all` and `desktop:build:linux:all` scripts shown here.

```bash
npm install
npm run desktop:dev
```

Run project commands in the ClipAnchor repository root. It contains both `package.json` and `src-tauri/`. If npm reports `Missing script: "clean"` or cannot read `package.json`, check `pwd` and `npm pkg get name`. The package name must be `clipanchor`.

Use the following command when a clean rebuild is needed:

```bash
npm run clean
```

The project includes `.cargo/config.toml`, so Cargo uses the configured sparse registry settings when resolving Rust dependencies.

### Check the installed version

```powershell
clipanchor.exe --version
clipanchor.exe -V
```

On macOS and Linux, pass the same flags to the installed `clipanchor` binary. The command prints the application version and exits without opening the main window or starting clipboard monitoring.

### Build installers

```bash
npm run desktop:build
```

This builds the host architecture. To select a macOS target, run one of these commands.

```bash
npm run desktop:build:macos-arm64
npm run desktop:build:macos-x64
```

#### Build Linux installers

Use a GNU/Linux host with [Node.js LTS](https://nodejs.org/en/download), npm and [stable Rust](https://rustup.rs/). The locked Vite version supports Node.js 20.x from 20.19.0, or 22.12.0 and later. Run all commands from the repository root.

| Target | Rust target | DEB | RPM | Single build |
|---|---|---|---|---|
| x64 | `x86_64-unknown-linux-gnu` | `amd64` | `x86_64` | `npm run desktop:build:linux-x64` |
| ARM64 | `aarch64-unknown-linux-gnu` | `arm64` | `aarch64` | `npm run desktop:build:linux-arm64` |

**Native dependencies.** On Ubuntu, install the host development libraries and the tools used to inspect both package formats. Other distributions may use different package names. See [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
sudo apt update
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev \
  binutils dpkg tar rpm rpm2cpio cpio
```

Check the active toolchain, installed targets and host libraries. A successful `pkg-config --exists` check exits with code 0.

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

For a native build, use the row that matches your host. If the target is missing, run `rustup target add` followed by the Rust target in that row. Install npm dependencies once with `npm install --registry=https://registry.npmmirror.com`, then run the single build command. An ARM64 host can build ARM64 directly. The combined command requires an x64 host.

**Cross-compile ARM64 on Ubuntu x64.** Prepare the cross compiler and target libraries once, as a regular user. Skip this step for native builds.

```bash
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
bash scripts/prepare-linux-arm64.sh
```

The [preparation script](scripts/prepare-linux-arm64.sh) downloads GNU cross tools from the host’s Ubuntu repositories. It uses a separate APT index and the Ubuntu archive keyring to fetch ARM64 libraries from the Tsinghua Ubuntu Ports mirror for the host release. It unpacks the tools and sysroot under `.cache/linux-arm64/` without changing system APT sources, enabling a foreign architecture or replacing host libraries. Installing the Rust target alone does not provide these libraries.

When cross-compiling, the build script configures the target C compiler, archiver and linker for ARM64, including the bundled SQLite and AWS-LC builds. Tauri compiles first, then bundles with the target’s `pkg-config` paths. Avoid global compiler overrides and never use `PKG_CONFIG_ALLOW_CROSS=1` to bypass a missing dependency.

To build only ARM64 on x64 after setup, install npm dependencies as above and run `npm run desktop:build:linux-arm64`.

**Build both architectures.** The clean step removes `node_modules/` and `src-tauri/target/`. Back up any development data under the latter first.

```bash
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:linux:all
```

The command cleans once, installs npm dependencies once, then builds and collects x64 followed by ARM64. With dependencies in place, `npm run desktop:build:linux:all` repeats both builds without cleaning. The first error stops the sequence. An ARM64 failure leaves the completed x64 packages in `release/`. Cleaning preserves both lockfiles, `.cache/linux-arm64/` and `release/`.

For each architecture the [collector](scripts/collect-release.mjs) requires one new DEB and one new RPM for the Cargo version. It checks package metadata, file lists, permissions, icons, desktop entries and the ELF in each package. It rejects packages missing the [`secret-tool` runtime dependency](#translation-keys-on-linux). You can build and inspect the packages without installing `secret-tool` on the build host. The only permitted difference from the Cargo executable is Tauri’s package type marker. Use the SHA-256 values printed for this run to identify the [four output files](#release-artifact-names). Older files can remain in `release/`.

##### Troubleshooting Linux builds

| Symptom | What to check |
|---|---|
| Missing npm script | Check the [working directory](#development) and confirm `package.json` lists both Linux targets. |
| `can't find crate for core` | Check the active Rust toolchain and add the missing target with `rustup target add`. |
| GTK or WebKitGTK lookup fails | Check the host modules above. For ARM64 cross-builds, check the sysroot below. WebKitGTK must provide `webkit2gtk-4.1.pc`. |
| Missing ARM64 compiler, `Scrt1.o` or incompatible library | Run the preparation script again. Check for conflicting `CC`, `CFLAGS`, `RUSTFLAGS` and library search paths. Use the target named in the error. |
| Collection cannot find a tool | Check that `dpkg-deb`, `rpm`, `rpmkeys`, `rpm2cpio`, `cpio`, `ar`, `tar` and `readelf` are in `PATH`. |

To inspect ARM64 search paths, run the following from the repository root. The include and library paths should point into the sysroot. An x86_64 library path indicates a configuration error.

```bash
sysroot="$PWD/.cache/linux-arm64/sysroot"
PKG_CONFIG_PATH= PKG_CONFIG_SYSROOT_DIR="$sysroot" PKG_CONFIG_FDO_SYSROOT_RULES=1 \
  PKG_CONFIG_LIBDIR="$sysroot/usr/lib/aarch64-linux-gnu/pkgconfig:$sysroot/usr/share/pkgconfig" \
  pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1 ayatana-appindicator3-0.1 librsvg-2.0 dbus-1
```

##### Package a Linux portable directory

After building the desired target, run its packaging command before the next clean. Each command reads only `src-tauri/target/<target-triple>/release/`.

```bash
sh scripts/package-portable.sh --target x86_64-unknown-linux-gnu
sh scripts/package-portable.sh --target aarch64-unknown-linux-gnu
```

The outputs are `release/portable/ClipAnchor_Linux_x64/` and `release/portable/ClipAnchor_Linux_arm64/`. After a host build with `npm run desktop:build`, use `sh scripts/package-portable.sh` without a target to copy from `src-tauri/target/release/` into `portable/ClipAnchor/`.

The packager checks the executable and any bundled `.so` files against the target architecture, copies available resources and creates an empty `data/`. The destination system must provide the [Linux desktop libraries](#linux-packages) and, for persistent translation keys, [`secret-tool` and Secret Service](#translation-keys-on-linux). The packager refuses to overwrite an existing output directory. To choose a fresh directory, run a command such as `sh scripts/package-portable.sh --target aarch64-unknown-linux-gnu release/portable/arm64-next`.

#### Build Windows installers

Install the [Windows build tools](#windows-build-tools), then run this command at the repository root in `cmd.exe` to build x64 and ARM64.

```cmd
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:windows:all
```

The script builds and collects x64 first, then ARM64, for [six installers](#release-artifact-names) in `release/`. Each architecture gets one NSIS EXE with an English/Simplified Chinese language selector and two MSIs (`en-US` and `zh-CN`).

For each architecture, the [collector](scripts/collect-release.mjs) checks that the PE architecture of the executable inside each installer matches the standalone `clipanchor.exe`. It also checks each MSI’s platform, version and language. Only after all three staged copies match their originals by SHA-256 does it move them into `release/`.

To add three x86 installers after the default build, run `npm run desktop:build:windows-x86`. To build all nine from scratch, use this command instead. It cleans and installs dependencies only once.

```cmd
npm run clean && npm install --registry=https://registry.npmmirror.com && npm run desktop:build:windows:all && npm run desktop:build:windows-x86
```

The build stops on the first failure. `clean` deletes `node_modules/` and `src-tauri/target/` but preserves `release/`. A default build leaves any older x86 installers in place. Identify this run’s installers by the filenames and digests in log lines matching `release/<filename> SHA-256 <digest>`.

With dependencies installed, run any single target directly without cleaning again. Use `npm run desktop:build` for the host architecture.

```cmd
npm run desktop:build:windows-x64
npm run desktop:build:windows-x86
npm run desktop:build:windows-arm64
```

##### Package a Windows portable directory

With dependencies installed, run these commands in `cmd.exe` at the repository root to build for the host architecture and package the result.

```cmd
npm run desktop:build
node scripts/package-portable.mjs
```

The packager reads only `src-tauri/target/release/` on Windows. Its `--target` option is Linux-only. The per-target directories from `desktop:build:windows:all` and the individual `desktop:build:windows-*` scripts cannot be used directly. The combined build does not create a portable directory.

By default, `portable/ClipAnchor/` contains `clipanchor.exe`, an empty `ClipAnchor.portable` marker, an empty `data/` directory and any `resources/` directory and DLLs present in the build. The packager refuses to overwrite an existing directory. To choose a new one, run `node scripts/package-portable.mjs portable/ClipAnchor-next`.

To move a portable copy, quit ClipAnchor and move the entire folder together, including the executable, marker, [data directory](#data-location), resources and DLLs.

##### Troubleshooting Windows builds

Check the failing target and the final error from its build script. If `aws-lc-sys` reports `stdalign_check.c` or `D9025` warnings and then stops with `NASM command not found!`, fix NASM first.

| Error | What to check |
| --- | --- |
| `requires nasm.exe` or `NASM command not found` | For x86, install [NASM](#windows-build-tools) or check the existing installation with `nasm -version` using its full path. Retry the x86 build. |
| `requires clang-cl` | For ARM64, install the [Clang component](#windows-build-tools) or [LLVM for Windows](https://github.com/llvm/llvm-project/releases). |
| `link.exe not found` or missing `kernel32.lib` | Check MSVC for the target and the Windows SDK in Visual Studio Installer. Run `where cl` and `where link` in the target’s Developer Command Prompt. A regular Command Prompt may miss installed tools. |
| `can't find crate for core` | Check `rustup show active-toolchain` and add the missing [Rust target](#windows-build-tools) with `rustup target add`. |
| `failed to run light.exe` | Read the preceding WiX error, check the WiX download and enable VBScript in Windows Optional Features. |
| `7z.exe` missing or extraction fails | Run `where 7z.exe` in `cmd.exe`. Check that `PATH` points to the full 7-Zip installation with NSIS, Compound and CAB support. |
| `cscript.exe` or JScript fails | Run `where cscript.exe`. Check that Windows Script Host can run JScript and access Windows Installer through COM. |
| `Unexpected MSI metadata` | Check the reported `Template` platform against the target (`Intel` means x86), `ProductVersion` against the Cargo version and `ProductLanguage` against the filename (`en-US` = 1033, `zh-CN` = 2052). |
| `Missing script: "desktop:build:windows:all"` | Confirm the current directory contains both `package.json` and `src-tauri/`. Check that this checkout’s `package.json` defines the script. |

#### Build both macOS architectures

On macOS, add both Rust targets once, then run the combined build from the repository root.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run desktop:build:macos:all
```

The script builds and collects ARM64 first. Only after that succeeds does it build x64, without cleaning between targets. Each architecture gets its own APP and DMG in `release/`. Use `npm run desktop:build` for the host architecture alone.

#### Build output and package formats

Tauri writes installers to `src-tauri/target/release/bundle/` or `src-tauri/target/<target-triple>/release/bundle/` for target-specific builds. Project scripts then collect distributable artifacts into the root `release/` folder.

Linux targets include DEB and RPM. Windows targets include NSIS and MSI. On macOS, run `npm run desktop:build` in a logged-in desktop session. Allow Finder automation if prompted so Tauri can position the draggable app and Applications shortcut over the bilingual background. The build does not include Developer ID signing or notarization.

Tauri signs the complete app using `bundle.macOS.signingIdentity = "-"` before creating the DMG. Collection checks the signature, sealed resources, identifier, version and CPU of the original app, `ClipAnchor.app` inside the read-only mounted DMG and the standalone copy in `release/`. A failed check stops the build. Distribute the DMG for each architecture.

## Linux desktop notes

### Popup-position limitation

Linux currently does not expose the **Adjust popup position** setting. Under Wayland, the desktop compositor owns top-level window placement and applications cannot reliably force an absolute screen coordinate. ClipAnchor therefore hides this setting on Linux instead of presenting an option that may not work. Pinned popups remain always-on-top and can still be dragged manually.

### Global-shortcut limitation

Linux hides the global-shortcut setting. Wayland portal availability, desktop authorization, and GNOME shortcut behavior differ between distributions and sessions, so ClipAnchor avoids exposing a control that cannot be guaranteed to work reliably. Use the tray menu and main-window controls instead.

### Launch at startup

Linux autostart entries are written to `$XDG_CONFIG_HOME/autostart/clipanchor.desktop`, or `~/.config/autostart/clipanchor.desktop` when `XDG_CONFIG_HOME` is unset. ClipAnchor signs in directly in Lite mode.

## Basic usage

1. Start ClipAnchor and make sure **Pin Service** and **History Service** are enabled.
2. Copy text, images, or files to create compact desktop popups.
3. Select **Pin** to keep a popup above other windows and reveal actions such as **Copy** and **Unpin**.
4. On **Clipboard** or **Favorites**, use the fixed top bar to search the current list or select **Add text**. Text added from **Favorites** is automatically favorited. Use the record cards to favorite items, edit text, or pin items again.
5. Use Settings to adjust theme, language, scale, privacy filtering, auto-destroy delay, cleanup behavior, and shortcuts on supported platforms. Linux hides shortcut and popup-position controls.
6. With launch at startup enabled, ClipAnchor starts in Lite mode when you sign in. To restore the main window, choose **Show ClipAnchor** from the tray menu or left-click the tray icon once on supported desktops. On Windows and macOS, you can also use the configured shortcut.

**Find and copy a record.** On Windows and macOS, the global main-window shortcut selects the current search text on **Clipboard** or **Favorites** and preserves filters and checked items. Use ↑ or ↓ to choose a result and press Enter to copy. Settings inputs and open dialogs keep focus. Under **Main window after copying**, the default **Smart** setting hides the window after a successful copy only if you brought it up with the global shortcut. Choose **Keep open** or **Always hide** for a consistent action. These settings also apply to double-clicking a record and using its copy button.

**Close or quit on macOS.** The red button or ⌘W in the main window hides it and leaves background services running. Press ⌘Q or quit from the sidebar or tray to exit. **Dock icon** defaults to **Always show**. You can also choose **Hide when the main window closes** or **Always hide**. Minimizing leaves the window open. When the Dock icon is hidden, use the menu bar icon or global shortcut to bring the window back.

**Enter Lite automatically.** This option is off by default under **Settings → Sizing and timing**. Once enabled, Lite starts after the main window stays out of focus for 5 minutes. You can adjust the delay from 1 to 180 minutes. Refocusing or closing the window cancels the timer. Editing text or having unsaved settings prevents automatic entry. Lite temporarily hides the macOS Dock icon. Reopening the main window restores your Dock preference.

### Quick Entry on Windows and macOS

**Save and organize snippets.** In **Favorites**, choose **Save as snippet** on a text record. You can edit the snippet without changing the original favorite. In **Quick Entry**, choose **New snippet** to start from scratch. Clear the search box to drag snippets into order.

The first 10 positions form **Panel snippets**. When all 10 are taken, a new snippet goes into position 11, at the top of **More snippets**. Choose **Move to panel** to put a snippet in position 10. The previous occupant moves to **More snippets** and stays available.

**Paste into another app.** Focus an editable text field and press the Quick Entry shortcut. The panel shows up to two recent text records from history and up to 10 saved snippets. Click an item or use ↑ and ↓ to select it and press Enter to paste. To cancel, press Esc, press the shortcut again, or switch away from the panel.

The selected text stays on the clipboard after pasting. If the original field is no longer available or the clipboard write fails, the panel tells you what went wrong. If copying succeeded but the paste failed, you can paste the text manually.

**Choose the initial selection.** In Settings, **Default panel selection** offers 11 choices. Select **Most recently copied text** or a frequent snippet position from 1 to 10. The default is **Frequent snippet 1**. The position follows the current order. If that position is missing, the panel selects the first snippet for that session. If the chosen group is empty, it selects the first item in the other group. Your preference stays saved.

Settings dropdowns open above or below the control to fit the available space. Scroll to see more options, or use ↑ and ↓ to move, Enter to confirm and Esc to cancel.

**History transfers.** JSON and CSV history exports do not include independently saved snippets or their order. Importing history leaves your snippets unchanged.

## Extension language packs

ClipAnchor includes English and Simplified Chinese. Other languages can be loaded from local JSON extension packs.

### Translation references

Use these files when creating a language pack:

- English source messages and authoritative keys: [`src/locales/en.js`](src/locales/en.js)
- Public JSON template: [`docs/i18n/language-pack.template.json`](docs/i18n/language-pack.template.json)
- Detailed translation guide: [`docs/i18n/README.md`](docs/i18n/README.md)

Copy the keys from the `messages` object in `src/locales/en.js` and translate the values only. Do not translate, delete, or arbitrarily rename message keys.

### Minimum compatible structure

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

This example demonstrates the structure only. A distributable pack should contain every current UI key from `src/locales/en.js`.

Language-pack requirements:

- Save the file as UTF-8.
- Use valid JSON without comments or trailing commas.
- Keep `messages` as an object with string keys and string values.
- Preserve placeholders such as `{language}`, `{count}`, `{error}`, and `{days}`.
- Preserve JSON escapes such as `\n` and `\"`.
- Do not store API keys, clipboard content, or other private data in a language pack.
- `message_status` may initially be empty for a manually created pack.

### Filename and language-code standard

Use an IETF BCP 47-style language tag as the filename:

| Language | Filename |
|---|---|
| Japanese | `ja.json` |
| French | `fr.json` |
| German | `de.json` |
| Spanish | `es.json` |
| Brazilian Portuguese | `pt-BR.json` |
| Traditional Chinese, Taiwan | `zh-TW.json` |
| Serbian, Latin script | `sr-Latn.json` |

Naming rules:

- Use hyphens (`-`), not underscores (`_`).
- Primary language subtags are normally lowercase, such as `fr` and `ja`.
- Script subtags use title case, such as `Latn` and `Hant`.
- Region subtags are normally uppercase, such as `BR` and `TW`.
- Do not use spaces or display names such as `French.json`.
- The JSON `code` should match the filename without `.json`.
- `auto`, `en`, `en-*`, `zh`, `zh-CN`, and `zh-Hans*` are reserved for automatic or built-in language handling.

### Install a language pack

In Settings, click **Open language folder** to open `locales/` in the [active data directory](#data-location). Copy the completed JSON file there, then click **Reload language files** in Settings. ClipAnchor rescans the folder immediately without restarting.

### Incremental update rules

ClipAnchor compares each extension pack with the current English messages:

| State | Detection | Result |
|---|---|---|
| Missing entry | The English key exists but is absent from `messages` | Add it to the update set. |
| Changed source | Current English text does not match the stored `source_hash` | Mark the translation as outdated. |
| Removed entry | The pack contains a key no longer present in English | Remove it locally without calling a translation API. |
| Manual edit | Current translation does not match the stored `translation_hash` | Set `modified: true` and preserve the human-edited value. |
| Damaged file | JSON cannot be parsed, the structure is invalid, or no usable messages exist | Mark the pack as corrupt and require repair or regeneration. |

`source_hash` and `translation_hash` are lightweight change fingerprints, not cryptographic security hashes.

The incremental-update policy is:

1. Translate only missing entries and entries whose English source changed.
2. Reuse unchanged translations.
3. Remove retired keys locally.
4. Preserve detected human edits rather than overwriting them automatically.
5. Manually review a human-edited entry when its corresponding English source later changes.

### Troubleshooting

- **Update available** means the pack remains usable but has missing, changed, or retired keys.
- **File error/corrupt** means the pack cannot be safely loaded.
- If a language is missing, use **Open language folder** in Settings to check that the file is in the active `locales/` folder. Check that its filename is a valid language tag followed by `.json` and that the JSON is valid.
- After editing a file, click **Reload language files** in Settings.
- English fallback text usually indicates missing message keys.
- Broken runtime text usually indicates that an original `{...}` placeholder was changed or removed.

## Data location

Back up the entire active data directory with ClipAnchor closed. Portable layouts use `data/` beside the executable. Homebrew keeps these files outside the installed package.

- On Windows, the portable package automatically creates an empty `ClipAnchor.portable` file beside `clipanchor.exe`. With this marker, ClipAnchor always uses the adjacent `data/` directory and updates in place. Without it, ClipAnchor uses the installed app’s `%LOCALAPPDATA%\ClipAnchor\data` directory, even if a local `data/` folder exists. ClipAnchor does not search for, migrate or delete old data directories.
- macOS uses `~/Library/Application Support/ClipAnchor`.
- On Linux, `--portable` or `CLIPANCHOR_PORTABLE=1` forces the use of `data/` beside the executable. Otherwise, ClipAnchor checks `CLIPANCHOR_DATA_DIR`, then tries a writable `data/` beside the executable, and finally uses `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`. The Homebrew launcher sets `CLIPANCHOR_DATA_DIR` to that user directory unless you have already set it.

The following tree shows the contents of that directory.

```text
data/
├── clipanchor.db
├── settings.json
├── locales/
├── resources/
├── exports/        # History exports go to the location chosen in the system Save dialog.
├── webview2/       # Windows only, under the active data directory.
├── updates/
└── logs/
    ├── clipanchor.log
    └── clipanchor-*.log
```

Logs rotate automatically when the active file grows too large. Settings → Log management provides log-size information, configurable retention, access to the log directory, refresh, and cleanup controls.

To move a portable installation, copy the entire folder, including the application, `data/` and, on Windows, the `ClipAnchor.portable` marker. Back up the folder before replacing it. Git ignores the default `portable/` and `release/portable/` directories in this repository. Keep custom output directories and their contents out of commits.

## Privacy and data safety

ClipAnchor processes copied text, images, and file paths.

- Avoid retaining sensitive clipboard content on shared devices.
- Configure privacy filtering, content-type filters, and cleanup rules for the intended workflow.
- Sanitize logs and screenshots before publishing an issue.
- Never commit `data/`, `.env` files, API keys, signing certificates, private keys, or local build credentials.
- Back up records that must be retained before clearing local data.

## Update channel

ClipAnchor can silently check GitHub Releases at startup when **Auto update** is enabled in Settings. Startup checks do not open the update card for checking, no-update, generic failures, or releases without a compatible package.

A foreground prompt appears only when a compatible package is ready to install. Network and download failures remain visible during manual checks but do not create a repeated startup prompt.

**Check update** shows progress and the result. Only stable `release-vX.Y.Z` versions are eligible. You can download previews manually from [Releases](https://github.com/SELFEMO/ClipAnchor/releases).

- On Windows, `install-windows.ps1` uses the native system architecture for a first install. In-app updates select the NSIS EXE for the running app’s architecture (x64, ARM64 or x86). If it is missing, the updater does not switch architectures or use an MSI. Installed copies use `/S`. Portable copies use `/S /NS /D=<original directory>` to update in place. If an old WiX entry remains after an NSIS upgrade, uninstalling it can delete files in the portable folder.
- macOS selects the matching DMG and verifies the staged app before replacing the installed copy. It preserves any legacy in-bundle data under `~/Library/Application Support/ClipAnchor/legacy-bundle-data-<attempt>`.
- Linux system updates require the running architecture (x64 or ARM64), Tauri’s DEB/RPM marker, the distribution’s `ID` or `ID_LIKE` and the installed `clip-anchor` package record to agree. ClipAnchor resolves the executable path and checks ownership with `dpkg-query` or `rpm`. Ambiguous ownership or a missing asset stops automatic updates. It never substitutes another architecture or format. Update portable copies manually.
- For Homebrew, use the upgrade command in the table above. ClipAnchor skips installer downloads when it identifies a managed copy from the Caskroom app link or Linux Cellar path.

**Upgrading from 1.0.2.** That client requires a separate checksum file. For the first release without one, upgrade once via Homebrew or install the matching package manually. Subsequent builds use the GitHub digest directly.

ClipAnchor caches packages in `updates/` under the [active data directory](#data-location). It reuses a complete file only if the asset URL fingerprint, expected size and SHA-256 match. Reusing a cached file leaves older packages in place. For a new download, ClipAnchor uses HTTPS with approved GitHub hosts, writes to a temporary file and renames it after verification. Only then does it remove older packages. A cleanup failure produces a warning and does not block the update.

**Install now** rejects paths outside this `updates/` folder and files that do not match the download record. On supported platforms a separate helper performs the replacement and restarts the app.

On Linux, **Install now** rechecks the channel, cache filename, receipt, SHA-256 and package name, version and architecture. After you confirm, the helper checks the staged copy and uses `pkexec` only for `dpkg` or `rpm`. It restarts ClipAnchor as your desktop user and waits for the target executable to confirm startup. Without `pkexec`, ClipAnchor asks `xdg-open` to open the verified package and stays open. Complete the installation and restart manually.

The helper does not download missing dependencies. When upgrading an older Linux package, check [`secret-tool`](#translation-keys-on-linux) first. If a dependency is missing, use [APT or DNF](#linux-packages) with the verified package for the same architecture and format.

## Project layout

| Path | Purpose |
|---|---|
| `src/index.html` | Vite entry for the desktop application. Production builds emit `dist/index.html` for the Tauri main and popup windows. |
| `src/` | React frontend, including the main shell, Clipboard and Favorites, Quick Entry, Settings, clipboard popups, the Quick Entry panel, the macOS permission guide, API wrapper, localization, hooks, and global styles. |
| `src/locales/` | Built-in English and Simplified Chinese message sources. |
| `src-tauri/` | Rust/Tauri backend for clipboard monitoring, database access, tray, autostart, shortcuts, single instance, updates, and window control. The product version is set only in `src-tauri/Cargo.toml`; installers inherit it, and npm package files are synced from it. |
| `data/` | Portable runtime data for the database, settings, language packs, resources, updates and logs. The system Save dialog lets you choose a separate location for history exports. |
| `docs/index.html` | Standalone website for GitHub Pages or static hosting; it is not part of the desktop runtime. |
| `docs/i18n/` | Public extension-language documentation and JSON template. |
| `scripts/` | Development, validation, cleanup, release collection, and portable-package scripts. |
| `.cache/linux-arm64/` | Local APT metadata, GNU cross tools and the ARM64 sysroot. |
| `portable/` | Default output for portable packaging without an explicit target. |
| `release/` | Collected installers, standalone macOS app copies and target-specific Linux portable directories under `release/portable/`. |

## Release artifact names

The release collector uses these stable names for installers and local app copies.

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

Actual output depends on the host operating system, CPU architecture, and installed Tauri bundling toolchain.

### Publishing to Homebrew

1. Confirm `[package].version` in `src-tauri/Cargo.toml` and build each platform from the same commit. Check the macOS signature results. The clean script preserves `release/`, so select only this build’s installers.
2. Create a draft with the matching `release-vX.Y.Z` tag. Upload both macOS DMGs and the DEB and RPM for each Linux architecture you publish. For each Windows architecture you publish (x64 and ARM64 by default, x86 optional), upload its NSIS EXE and both localized MSIs. Keep local app copies and portable data directories out of the release. No separate checksum file is needed.
3. Confirm each [GitHub asset](https://docs.github.com/en/rest/releases/assets) has `state: uploaded` and a `sha256:` digest with 64 hexadecimal digits. Leave **Set as a pre-release** off and publish. For a preview, use `pre-release-vX.Y.Z` and select **Set as a pre-release**.
4. Review the [Homebrew workflow](.github/workflows/homebrew.yml). It checks the release tag against Cargo. The Cask requires both DMGs. The Formula tracks each Linux DEB’s version, URL and SHA-256 independently. A missing or unfinished ARM64 upload leaves its previous entry intact, or omits it on first publication. The x64 Formula entry and the Cask can still advance. Duplicate assets, unexpected URLs or invalid digests on uploaded targets stop the sync before any recipe is written.

The workflow reads ClipAnchor with `contents: read`. The existing `HOMEBREW_TAP_TOKEN` needs **Contents → Read and write** only on `SELFEMO/homebrew-tap`. It pushes only changed ClipAnchor recipes from the [templates](.github/homebrew/) to `main`. The old root recipes remain frozen pending installation and migration checks.

**Manual sync.** After adding missing assets or resolving a push conflict, open [Publish ClipAnchor to Homebrew](https://github.com/SELFEMO/ClipAnchor/actions/workflows/homebrew.yml) → **Run workflow**, select `main` and enter the original `release_tag` (for example, `release-v1.0.2`). This uses the current logic and the tagged Cargo version. It skips older versions independently for the Cask and each Linux architecture. Unchanged recipes produce no commit.

Never replace an existing installer under a published tag. Bump the patch version for fixes. Sync rejects a changed digest already pinned under the same tag. GitHub digests verify file contents against the uploaded assets. They do not authenticate the developer or protect against a compromised publishing account.

## Reporting issues

A useful issue report includes:

- operating system and version;
- ClipAnchor version;
- clear reproduction steps;
- expected and actual behavior;
- sanitized logs;
- screenshots or recordings when necessary.

Do not publish clipboard content, access tokens, private paths, or other sensitive information.

## Contributing

1. Fork the repository and create a focused branch.
2. Install dependencies and verify that development mode starts.
3. Keep English and Simplified Chinese message keys synchronized.
4. Update both built-in language files whenever UI text changes.
5. Verify extension-pack incremental updates after adding or changing English keys.
6. Run the available build, formatting, and static checks before committing.
7. Open a pull request with a clear change summary and validation notes.

Recommended commit style:

```text
feat: add clipboard filter
fix: preserve manually edited translations
docs: improve language-pack guide
```

## License

ClipAnchor is licensed under the Apache License 2.0. See the root [`LICENSE`](LICENSE) file for the full license text.

## Data safety and recovery

- Unreadable settings start with clipboard capture paused. The original settings file is preserved, and recovery saves retain a separate copy of damaged input.
- Pausing skips clipboard changes made while paused. Resuming establishes a fresh baseline; only subsequent copy actions are captured.
- With history disabled, popup edits stay temporary. Explicitly favoriting a popup saves its latest content; pinning a window only keeps that window visible.
- Clipboard images and their previews are retained while referenced by history or an open popup. Removing the last reference releases both files; failed cleanup is retried during maintenance/startup.
- Translation credentials use Windows DPAPI, macOS Keychain or [Linux Secret Service](#translation-keys-on-linux). ClipAnchor reads back and verifies securely saved keys before removing legacy credential files. Warnings distinguish session-only changes, unverified saves and incomplete cleanup. Ordinary settings and popup events never contain keys.
- JSON/CSV history exports contain metadata and resource paths, not an embedded cross-device image backup. Import validates all rows and referenced resources before committing the batch.
- Automatic installation requires the exact installer’s GitHub SHA-256 digest. A missing or invalid digest or a mismatched download stops installation and leaves the release page available.
