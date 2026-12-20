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

ClipAnchor is designed to stay **portable** and **quiet**. Portable layouts keep a `data/` folder beside the executable. Homebrew installations use a separate [user data folder](#data-location). When launched at system startup, ClipAnchor enters Lite mode by default: no main window is shown, while the tray icon, clipboard monitor, and database service keep running silently.

> This project is still undergoing continuous development. Before downloading, installing, or upgrading, we recommend that you read the release notes and back up your important data.

## AI development notice

This project was implemented with AI-assisted programming.

Before public release or production use, review the code, test every target platform, verify clipboard capture, popup, history, autostart, installer, and update behavior with your own sample set, and confirm all third-party binary licenses.

## Current Verification Status

| Platform | Status | Notes |
|---|---|---|
| Windows x64 | Verified | Basic desktop, tray, clipboard, history, update, and CLI smoke tests passed. |
| Windows ARM64 | Pending | Needs real-device package and runtime verification. |
| macOS ARM64 | Verified | Apple Silicon APP/DMG runtime smoke tests passed. |
| macOS x64 | Pending | The Intel DMG is available in release-v1.0.2. Runtime verification on an Intel Mac is pending. |
| Linux x64 | Verified | Ubuntu x64 compilation, desktop launch, tray, clipboard, history, Lite-mode autostart, and core settings have been verified. Global-shortcut and popup-position controls are intentionally hidden because Linux desktop and Wayland APIs cannot provide consistent behavior across environments. |
| Linux ARM64 | Pending | Needs ARM64 Linux package and runtime verification. |

This table is a compact release checklist. Re-test long-running background behavior, autostart Lite mode, installer handoff, and update delivery before publishing a new build.

## Features

| Area | Capability |
|---|---|
| Pinned popups | Creates an independent desktop popup for each copy action, with Pin, Copy, Unpin, auto-destroy, drag, and smart stacking. |
| Clipboard types | Supports text, images, files, and mixed clipboard content. |
| Lite mode | Startup launch runs silently without showing the main window; the UI can be restored from the tray, or from a shortcut on supported platforms. |
| Single instance | Relaunching ClipAnchor activates and foregrounds the existing main window instead of leaving another long-running process. |
| History | Local SQLite history with search, type filters, text editing, single delete, batch delete, and pin-from-history. |
| Favorites | Favorite items are shown separately and remain in normal history; normal cleanup keeps them by default. |
| Privacy filter | Off by default. Light checks copied text and file paths and skips potentially sensitive content. |
| Shortcuts | Global actions for the pin service, history service, main window, Lite mode, and theme on Windows and macOS; the setting is hidden on Linux. |
| Data tools | Import/export JSON or metadata-complete CSV history, clean records by age, show the database location, and manage rotated runtime logs. |
| Appearance | Dark, light, and system themes, UI scale, popup scale, transient scrollbars, and animation controls. |
| Localization | Built-in English and Simplified Chinese, plus local extension language packs with incremental updates. |
| Local data | History, settings, resources, exports, language packs, updates, and logs share one data directory. |

## Download and installation

Download the installer for your platform from [GitHub Releases](https://github.com/SELFEMO/ClipAnchor/releases). Windows and Linux packages target x64. macOS has separate Apple Silicon and Intel DMGs.

1. Open the latest stable `release-vX.Y.Z` release.
2. Download an asset that matches the operating system and CPU architecture.
3. Install the package. On macOS, drag **ClipAnchor** to **Applications** in the DMG, wait for the copy to finish, eject the disk image and open the installed app.
4. Start ClipAnchor and configure privacy filtering, appearance, language, cleanup behavior, and shortcuts where supported.

### First launch on macOS

New builds use Ad-hoc signing. They have no Developer ID signature or Apple notarization. The Cask preserves quarantine.

- **Developer cannot be verified.** If you trust the source and have verified the download, try opening ClipAnchor, then use **System Settings → Privacy & Security → Open Anyway** for this app. See [Apple’s instructions](https://support.apple.com/en-us/102445).
- **App is damaged.** Stop and check the CPU architecture and the DMG’s SHA-256 against the digest for that exact GitHub asset. Check the installed bundle with `codesign --verify --deep --strict --verbose=2 "/Applications/ClipAnchor.app"`. A modified resource or invalid nested signature can cause this alert. If verification fails, download a fresh copy or report the release.

### Homebrew

<a href="https://github.com/SELFEMO/homebrew-tap"><img src="docs/assets/selfemo-brew-tap.svg" width="56" height="56" alt="SELFEMO Homebrew Tap"></a>

[SELFEMO Homebrew Tap](https://github.com/SELFEMO/homebrew-tap) distributes stable ClipAnchor releases. Review the [macOS Cask](https://github.com/SELFEMO/homebrew-tap/blob/main/Casks/clipanchor.rb) or [Linux Formula](https://github.com/SELFEMO/homebrew-tap/blob/main/Formula/clipanchor.rb) before installing.

| Task | macOS · Apple Silicon / Intel | Linux · x86_64 |
|---|---|---|
| Install | `brew install --cask selfemo/tap/clipanchor` | `brew install --formula selfemo/tap/clipanchor` |
| Upgrade | `brew upgrade --cask selfemo/tap/clipanchor` | `brew upgrade --formula selfemo/tap/clipanchor` |
| Uninstall | `brew uninstall --cask selfemo/tap/clipanchor` | `brew uninstall --formula selfemo/tap/clipanchor` |

You can register the tap first with `brew tap selfemo/tap`. Installing by full name trusts just that item. To grant [explicit trust](https://docs.brew.sh/Tap-Trust), use `brew trust --cask selfemo/tap/clipanchor` on macOS or `brew trust --formula selfemo/tap/clipanchor` on Linux.

- **macOS** — Intel support requires a Cask that lists both architectures. If the tap still lists only ARM64, use the Intel DMG. A normal uninstall keeps user data. `--zap` also removes the app’s data and login files.
- **Linux** — Install `libwebkit2gtk-4.1-0`, `libgtk-3-0` and `libayatana-appindicator3-1` or their distribution equivalents before launching.

#### Moving from selfemo/clipanchor

Quit ClipAnchor completely and back up the active data folder. On macOS this is `~/Library/Application Support/ClipAnchor`. On Linux keep the same `CLIPANCHOR_DATA_DIR` or its default `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`.

1. Run `brew uninstall --cask selfemo/clipanchor/clipanchor` on macOS or `brew uninstall --formula selfemo/clipanchor/clipanchor` on Linux. **Do not use `--zap`**. It removes macOS data and login helper files.
2. Run `brew untap selfemo/clipanchor`, then use the install command above.
3. Open ClipAnchor and check history, settings, language packs, resources and launch at login.

### Windows

The [Windows x64 installer script](scripts/install-windows.ps1) selects the highest stable version, verifies the downloaded NSIS EXE against its GitHub SHA-256 digest, then installs silently into your chosen directory. It stops if the lookup or verification fails.

PowerShell:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/SELFEMO/ClipAnchor/main/scripts/install-windows.ps1))) -Destination 'D:\ClipAnchor' -Package 'ClipAnchor_Windows_x64.exe'
```

Command Prompt:

```cmd
powershell -NoProfile -Command "& ([scriptblock]::Create((irm https://raw.githubusercontent.com/SELFEMO/ClipAnchor/main/scripts/install-windows.ps1))) -Destination 'D:\ClipAnchor' -Package 'ClipAnchor_Windows_x64.exe'"
```

`-Package` is optional. The script accepts only `ClipAnchor_Windows_x64.exe`. Use the localized MSI files for manual installation.

When no compatible package is available, build ClipAnchor from source. Back up important files under `data/` before upgrading or replacing a portable installation.

## Quick start

### Requirements

- Git
- Node.js and npm
- Rust toolchain
- Platform-specific dependencies required by Tauri
- Microsoft Visual Studio Build Tools and WebView2 Runtime for Windows development
- The appropriate native build environment for macOS or Linux packaging

### Development

```bash
git clone https://github.com/SELFEMO/ClipAnchor.git
cd ClipAnchor
npm install
npm run desktop:dev
```

Run `npm install` and `npm run desktop:dev` inside the cloned `ClipAnchor` directory. Running them from the parent directory causes a `Could not read package.json` error.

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

Target-specific build commands currently include:

```bash
npm run desktop:build:windows-x64
npm run desktop:build:macos-arm64
npm run desktop:build:macos-x64
npm run desktop:build:linux-x64
```

On Ubuntu, install Tauri's native build dependencies before the first Linux x64 build:

```bash
sudo apt update
sudo apt install -y build-essential curl wget file libssl-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libwebkit2gtk-4.1-dev
rustup target add x86_64-unknown-linux-gnu
npm run desktop:build:linux-x64
```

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
6. After enabling launch at startup, ClipAnchor signs in silently in Lite mode. Double-click the tray icon or choose **Show ClipAnchor** to restore the main window; Windows and macOS can also use the configured shortcut.

**Find and copy a record.** On Windows and macOS, the global main-window shortcut selects the current search text on **Clipboard** or **Favorites** and preserves filters and checked items. Use ↑ or ↓ to choose a result and press Enter to copy. Settings inputs and open dialogs keep focus. Under **Main window after copying**, the default **Smart** setting hides the window after a successful copy only if you brought it up with the global shortcut. Choose **Keep open** or **Always hide** for a consistent action. These settings also apply to double-clicking a record and using its copy button.

**Close or quit on macOS.** The red button or ⌘W in the main window hides it and leaves background services running. Press ⌘Q or quit from the sidebar or tray to exit. **Dock icon** defaults to **Always show**. You can also choose **Hide when the main window closes** or **Always hide**. Minimizing leaves the window open. When the Dock icon is hidden, use the menu bar icon or global shortcut to bring the window back.

**Enter Lite automatically.** This option is off by default under **Settings → Sizing and timing**. Once enabled, Lite starts after the main window stays out of focus for 5 minutes. You can adjust the delay from 1 to 180 minutes. Refocusing or closing the window cancels the timer. Editing text or having unsaved settings prevents automatic entry. Lite temporarily hides the macOS Dock icon. Reopening the main window restores your Dock preference.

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

Copy the completed JSON file to:

```text
data/locales/
```

Return to Settings and click **Reload language packs** beside **Open language folder**. The backend immediately rescans the active `data/locales/` directory, so the tray process and application do not need to restart.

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
- When a language does not appear, confirm that the file is under `data/locales/`, uses `.json`, has a valid language-tag filename, and contains valid JSON.
- After editing a file, click **Reload language packs**. If it still does not appear, verify the active language-directory path shown in Settings.
- English fallback text usually indicates missing message keys.
- Broken runtime text usually indicates that an original `{...}` placeholder was changed or removed.

## Data location

Back up the entire active data directory with ClipAnchor closed. Portable layouts use `data/` beside the executable. Homebrew keeps these files outside the installed package.

- macOS uses `~/Library/Application Support/ClipAnchor`.
- Linux Homebrew uses `CLIPANCHOR_DATA_DIR`, which defaults to `${XDG_DATA_HOME:-$HOME/.local/share}/ClipAnchor/data`.

The following tree shows the contents of that directory.

```text
data/
├── clipanchor.db
├── settings.json
├── locales/
├── resources/
├── exports/        # JSON and CSV history exports include record metadata.
├── updates/
└── logs/
    ├── clipanchor.log
    └── clipanchor-*.log
```

Logs rotate automatically when the active file grows too large. Settings → Log management provides log-size information, configurable retention, access to the log directory, refresh, and cleanup controls.

For a portable installation, move the application and its `data/` directory together. Keep a backup before replacing either.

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

- Windows x64 uses `ClipAnchor_Windows_x64.exe` with `/S`. Portable layouts also pass `/D=` for the current directory. If an old WiX entry remains after an NSIS upgrade, uninstalling it can delete files in the portable folder.
- macOS selects the matching DMG and verifies the staged app before replacing the installed copy. It preserves any legacy in-bundle data under `~/Library/Application Support/ClipAnchor/legacy-bundle-data-<attempt>`.
- Linux system installations use the matching DEB or RPM. Unpacked copies require a manual update.
- For Homebrew, use the upgrade command in the table above. ClipAnchor skips installer downloads when it identifies a managed copy from the Caskroom app link or Linux Cellar path.

**Upgrading from 1.0.2.** That client requires a separate checksum file. For the first release without one, upgrade once via Homebrew or install the matching package manually. Subsequent builds use the GitHub digest directly.

A complete package under `data/updates/` is reused only when its release-asset fingerprint, expected size, and SHA-256 hash match. Downloads use HTTPS GitHub hosts only and are written to a temporary sibling file before rename. **Install now** refuses paths outside `data/updates/` or status metadata that does not match the downloaded file, then uses a detached platform handoff and restarts ClipAnchor after a successful replacement when supported.

## Project layout

| Path | Purpose |
|---|---|
| `src/index.html` | Vite entry for the desktop application. Production builds emit `dist/index.html` for the Tauri main and popup windows. |
| `src/` | React frontend, including the main shell, Clipboard page, Settings page, popup page, API wrapper, localization, hooks, and global styles. |
| `src/locales/` | Built-in English and Simplified Chinese message sources. |
| `src-tauri/` | Rust/Tauri backend for clipboard monitoring, database access, tray, autostart, shortcuts, single instance, updates, and window control. The product version is set only in `src-tauri/Cargo.toml`; installers inherit it, and npm package files are synced from it. |
| `data/` | Portable runtime data for the database, settings, language packs, resources, exports, updates, and logs. |
| `docs/index.html` | Standalone website for GitHub Pages or static hosting; it is not part of the desktop runtime. |
| `docs/i18n/` | Public extension-language documentation and JSON template. |
| `scripts/` | Development, validation, cleanup, release collection, and portable-package scripts. |
| `release/` | Collected installers and standalone macOS app copies. |

## Release artifact names

The release collector uses these stable names for installers and local app copies.

```text
ClipAnchor_Windows_x64_en-US.msi
ClipAnchor_Windows_x64_zh-CN.msi
ClipAnchor_Windows_x64.exe
ClipAnchor_macOS_arm64.app
ClipAnchor_macOS_arm64.dmg
ClipAnchor_macOS_x64.app
ClipAnchor_macOS_x64.dmg
ClipAnchor_Linux_x64.deb
ClipAnchor_Linux_x64.rpm
```

Actual output depends on the host operating system, CPU architecture, and installed Tauri bundling toolchain.

### Publishing to Homebrew

1. Confirm `[package].version` in `src-tauri/Cargo.toml` and build each platform from the same commit. Check the macOS signature results. The clean script preserves `release/`, so select only this build’s installers.
2. Create a draft with the matching `release-vX.Y.Z` tag. Upload the two DMGs, the NSIS EXE, both localized MSIs, the DEB and the RPM when available. Keep standalone apps local. No separate checksum file is needed.
3. Confirm each [GitHub asset](https://docs.github.com/en/rest/releases/assets) has `state: uploaded` and a `sha256:` digest with 64 hexadecimal digits. Leave **Set as a pre-release** off and publish. For a preview, use `pre-release-vX.Y.Z` and select **Set as a pre-release**.
4. Review the [Homebrew workflow](.github/workflows/homebrew.yml). On publication it reads the release by ID and checks the tag against Cargo. Both DMGs are required for the Cask. The Linux Formula uses the x64 DEB independently. Missing or unfinished packages leave the corresponding recipe untouched. An invalid digest on an uploaded target stops all writes.

The workflow reads ClipAnchor with `contents: read`. The existing `HOMEBREW_TAP_TOKEN` needs **Contents → Read and write** only on `SELFEMO/homebrew-tap`. It pushes only changed ClipAnchor recipes from the [templates](.github/homebrew/) to `main`. The old root recipes remain frozen pending installation and migration checks.

**Manual sync.** After adding missing assets or resolving a push conflict, open [Publish ClipAnchor to Homebrew](https://github.com/SELFEMO/ClipAnchor/actions/workflows/homebrew.yml) → **Run workflow**, select `main` and enter the original `release_tag` (for example, `release-v1.0.2`). This uses the current logic and the tagged Cargo version. Reruns skip older versions per recipe and produce no commit for unchanged files.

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
- Translation credentials use Windows DPAPI, macOS Keychain, or Linux Secret Service (`secret-tool`). If secure storage is unavailable, the interface reports session-only credentials; ordinary settings and popup events never contain keys.
- JSON/CSV history exports contain metadata and resource paths, not an embedded cross-device image backup. Import validates all rows and referenced resources before committing the batch.
- Automatic installation requires the exact installer’s GitHub SHA-256 digest. A missing or invalid digest or a mismatched download stops installation and leaves the release page available.
