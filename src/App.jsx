import { useEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Activity, CheckCircle2, ClipboardList, Copy, Download, Info, Loader2, LogOut, Minus, Moon, RefreshCw, Settings, Sparkles, Square, Star, Sun, TextCursorInput, TriangleAlert, X } from 'lucide-react';
import { api } from './api.js';
import { acceptSettings, createMutationQueue } from './settingsState.js';
import { updateAction } from './updateState.js';
import { createTranslator, getReferenceMessages } from './i18n.js';
import { resolveThemeClass, useDocumentThemeSync, useSystemThemePreference } from './theme.js';
import { shortcutDisplayTokens } from './shortcutDisplay.js';
import ClipboardPage from './pages/ClipboardPage.jsx';
import QuickEntryPage from './pages/QuickEntryPage.jsx';
import SettingsPage from './pages/SettingsPage.jsx';
import PopupWindow from './popup/PopupWindow.jsx';
import QuickEntryWindow from './popup/QuickEntryWindow.jsx';
import AccessibilityGuideWindow from './popup/AccessibilityGuideWindow.jsx';
import appIcon from './assets/clipanchor-icon.png';

function viewFromUrl() {
  const params = new URLSearchParams(window.location.search);
  return {
    view: params.get('view') || 'main',
    id: params.get('id') || ''
  };
}

function humanBytes(value) {
  if (!value || Number(value) <= 0) return '';
  const units = ['B', 'KB', 'MB', 'GB'];
  let size = Number(value);
  let index = 0;
  while (size >= 1024 && index < units.length - 1) {
    size /= 1024;
    index += 1;
  }
  return `${size.toFixed(size >= 10 || index === 0 ? 0 : 1)} ${units[index]}`;
}


function RuntimeWarning({ children, error }) {
  return (
    <p className={error ? 'runtime-warning is-error' : 'runtime-warning'} role="alert">
      <TriangleAlert size={17} aria-hidden="true" />
      <span>{children}</span>
    </p>
  );
}

function credentialWarning(t, settings) {
  const reason = settings.credential_warning;
  const message = t(reason) || t('credentialStorageUnavailable');
  if (reason === 'credentialVerificationFailed' || reason === 'credentialCleanupFailed') return message;
  return t(settings.credential_providers?.length ? 'credentialSessionActive' : 'credentialSessionOnly').replace('{reason}', message);
}

const updateMessageKeys = {
  auto_update_disabled: 'updateAutoDisabled',
  release_check_failed: 'updateReleaseCheckFailed',
  release_metadata_invalid: 'updateReleaseMetadataInvalid',
  download_failed: 'updateDownloadFailed',
  release_checksum_unavailable: 'updateChecksumUnavailable',
  download_digest_mismatch: 'updateDigestMismatch',
  asset_ambiguous: 'updateDuplicateAsset',
  asset_not_uploaded: 'updateUploadPending',
  asset_url_invalid: 'updateInvalidAssetUrl',
  homebrew_cask_update: 'updateHomebrewCask',
  homebrew_formula_update: 'updateHomebrewFormula',
  manual_update_required: 'updateManualChannel',
  update_install_failed: 'updateInstallFailed',
  update_install_succeeded: 'updateInstallSucceeded'
};

// 将后端离散更新状态映射为统一的弹窗图标、忙碌态与文案，未知状态回退到安装完成或占位提示。
// Map discrete backend update states to uniform dialog icons, busy flags, and copy, falling back to installed or placeholder copy for unknown states.
function updateDialogCopy(t, status) {
  const key = status?.status || 'checking';
  if (key === 'disabled') {
    return { icon: Info, tone: 'is-info', title: t('autoUpdate'), message: t('updateAutoDisabled') };
  }
  if (key === 'checking') {
    return { icon: Loader2, busy: true, title: t('updateCheckingTitle'), message: t('updateCheckingMessage'), detail: t('updateCheckingDetail') };
  }
  if (key === 'downloading') {
    return { icon: Download, busy: true, title: t('updateDownloadingTitle'), message: t('updateDownloadingMessage'), detail: t('updateDownloadingDetail') };
  }
  if (key === 'downloaded') {
    return { icon: CheckCircle2, tone: 'is-success', title: t('updateReadyTitle'), message: t('updateReadyMessage'), detail: t('updateReadyDetail') };
  }
  if (key === 'installing') {
    return { icon: Loader2, busy: true, title: t('updateInstallingTitle'), message: t('updateInstallingMessage'), detail: t('updateInstallingDetail') };
  }
  if (key === 'no_update') {
    return { icon: CheckCircle2, tone: 'is-success', title: t('updateNoUpdateTitle'), message: t('updateNoUpdateMessage'), detail: t('updateNoUpdateDetail') };
  }
  if (key === 'asset_unavailable') {
    return { icon: Info, tone: 'is-warning', title: t('updateAssetUnavailableTitle'), message: t('updateAssetUnavailableMessage'), detail: t('updateAssetUnavailableDetail') };
  }
  if (key === 'update_available' || key === 'manual_update') {
    return { icon: Download, title: t('updateAvailableTitle'), message: t('updateAvailableMessage'), detail: t('updateAvailableDetail') };
  }
  if (key === 'update_failed') {
    return { icon: Info, tone: 'is-error', title: t('updateFailedTitle'), message: t('updateFailedMessage'), detail: t('updateFailedDetail') };
  }
  const installed = status?.message === 'update_install_succeeded';
  return { icon: installed ? CheckCircle2 : Info, tone: installed ? 'is-success' : 'is-info', title: t('updatePlaceholderTitle'), message: t('updatePlaceholderMessage') };
}

function UpdateStatusDialog({ t, status, onClose, onInstall }) {
  const copy = updateDialogCopy(t, status);
  const resultMessage = updateMessageKeys[status?.message] ? t(updateMessageKeys[status.message]) : '';
  const Icon = copy.icon || Info;
  const downloaded = Number(status?.downloaded_bytes || 0);
  const total = Number(status?.total_bytes || 0);
  const progress = status?.status === 'downloading' && total > 0
    ? Math.min(100, Math.round((downloaded / total) * 100))
    : null;
  const action = updateAction(status);
  const showInstall = Boolean(action);
  const primaryLabel = action === 'install' ? t('updateInstallNow') : action === 'download' ? t('updateManualDownload') : t('ok');
  // 更新弹窗只保留必要的用户动作与结果，避免发布说明中的开发者链接或变更日志噪音直接暴露给用户。
  // The update dialog keeps only essential user actions and results so developer links or changelog noise from release notes are not exposed directly to users.
  const metaRows = [
    status?.current_version ? [t('updateCurrentVersion'), status.current_version] : null,
    status?.latest_version ? [t('updateLatestVersion'), status.latest_version] : null,
    status?.asset_name ? [t('updatePackage'), status.asset_name] : null,
    status?.checked_at ? [t('updateCheckedAt'), status.checked_at] : null,
  ].filter(Boolean);

  return (
    <div className="soft-modal-backdrop update-placeholder-backdrop" role="presentation" onMouseDown={copy.busy ? undefined : onClose}>
      <section className="soft-modal-card update-placeholder-card update-status-card" role="dialog" aria-modal="true" onMouseDown={(event) => event.stopPropagation()}>
        <span className={`settings-dialog-icon update-placeholder-icon ${copy.busy ? 'is-spinning' : copy.tone || 'is-info'}`}><Icon size={19} /></span>
        <div className="settings-dialog-copy update-placeholder-copy update-status-copy">
          <strong>{copy.title}</strong>
          {!resultMessage || !['disabled', 'update_failed'].includes(status?.status) ? <p>{copy.message}</p> : null}
          {resultMessage ? <p role="status">{resultMessage}</p> : null}
          {copy.detail && !resultMessage ? <p className="update-placeholder-note">{copy.detail}</p> : null}
          {progress !== null ? (
            <>
              <div className="update-progress">
                <span style={{ width: `${progress}%` }} />
              </div>
              <p className="update-size-line">{humanBytes(downloaded) || '0 B'} / {humanBytes(total)}</p>
            </>
          ) : null}
          {metaRows.length ? (
            <div className="update-meta-grid">
              {metaRows.map(([label, value]) => (
                <div key={label}>
                  <span>{label}</span>
                  <strong>{value}</strong>
                </div>
              ))}
            </div>
          ) : null}
        </div>
        <div className="settings-dialog-actions update-placeholder-actions">
          {copy.busy ? (
            <button className="secondary-button" disabled>{t('updatePleaseWait')}</button>
          ) : (
            <>
              {showInstall ? <button className="primary-button" onClick={onInstall}>{primaryLabel}</button> : <button className="primary-button" onClick={onClose}>{primaryLabel}</button>}
              {showInstall ? <button className="secondary-button" onClick={onClose}>{t('updateLater')}</button> : null}
            </>
          )}
        </div>
      </section>
    </div>
  );
}

function AppTitlebar({ t, isWindowMaximized }) {
  const actionLockRef = useRef(false);
  const resizeLabel = t(isWindowMaximized ? 'restore' : 'maximize');

  async function runWindowAction(action, fallback) {
    if (actionLockRef.current) return;
    actionLockRef.current = true;
    // 窗口控制按钮直接在 pointerup 阶段触发，是为了绕开 Windows 无边框拖拽区可能吞掉 click 事件的问题。
    // Window controls fire on pointerup to bypass Windows borderless drag regions that can swallow click events.
    try {
      await action();
    } catch (error) {
      console.error('ClipAnchor window action failed:', error);
      if (fallback) await fallback().catch((fallbackError) => console.error('ClipAnchor fallback window action failed:', fallbackError));
    } finally {
      window.setTimeout(() => { actionLockRef.current = false; }, 120);
    }
  }

  function stopWindowControlEvent(event) {
    event.preventDefault();
    event.stopPropagation();
  }

  function windowButtonProps(action, fallback) {
    return {
      type: 'button',
      onPointerDown: stopWindowControlEvent,
      onMouseDown: stopWindowControlEvent,
      onPointerUp: (event) => {
        if (event.button !== 0) return;
        stopWindowControlEvent(event);
        runWindowAction(action, fallback);
      },
      onClick: (event) => {
        stopWindowControlEvent(event);
        // 键盘激活没有 pointerup，保留原生按钮的 Enter/Space 行为才能让窗口控制可访问。
        // Keyboard activation has no pointerup, so preserve native Enter/Space behavior for accessible window controls.
        if (event.detail === 0) runWindowAction(action, fallback);
      }
    };
  }

  return (
    <div className="native-window-controls" aria-label={t('windowControls')}>
      <button {...windowButtonProps(() => api.minimizeWindow(), () => getCurrentWindow().minimize())} title={t('minimize') || 'Minimize'} aria-label={t('minimize') || 'Minimize'}><Minus size={14} /></button>
      <button {...windowButtonProps(() => api.toggleMaximizeWindow(), () => getCurrentWindow().toggleMaximize())} title={resizeLabel} aria-label={resizeLabel}>
        {isWindowMaximized ? <Copy size={13} /> : <Square size={13} />}
      </button>
      <button className="close-control" {...windowButtonProps(() => api.closeMainWindow('regular'), () => getCurrentWindow().close())} title={t('close') || 'Close'} aria-label={t('close') || 'Close'}><X size={14} /></button>
    </div>
  );
}

export default function App() {
  const route = useMemo(viewFromUrl, []);
  // 弹窗使用独立生命周期，避免它消费主窗口更新提示或调用无权限的主窗口命令。
  // Popups have a separate lifecycle so they cannot consume main-window update prompts or invoke main-only commands.
  if (route.view === 'quick-entry') return <QuickEntryWindow />;
  if (route.view === 'accessibility-guide') return <AccessibilityGuideWindow />;
  return route.view === 'popup' ? <PopupWindow id={route.id} /> : <MainApp />;
}

function MainApp() {
  const [boot, setBoot] = useState(null);
  const [bootError, setBootError] = useState('');
  const [actionError, setActionError] = useState('');
  const applySettings = (settings) => setBoot((current) => current ? { ...current, settings: acceptSettings(current.settings, settings) } : current);
  const [tab, setTab] = useState('clipboard');
  const [focusQuickShortcut, setFocusQuickShortcut] = useState(false);
  const [titlebarContent, setTitlebarContent] = useState(null);
  const [shortcutActivation, setShortcutActivation] = useState(false);
  const [editing, setEditing] = useState(false);
  const liteTimerRef = useRef(null);
  const mainHiddenRef = useRef(false);
  const liteMinutes = boot?.settings.light_mode_minutes;
  const autoLite = boot?.settings.auto_light_mode_enabled && Number.isFinite(liteMinutes) && liteMinutes > 0;
  const [refreshKey, setRefreshKey] = useState(0);
  const [updateDialogOpen, setUpdateDialogOpen] = useState(false);
  const [updateStatus, setUpdateStatus] = useState(null);
  const queueUpdate = useMemo(createMutationQueue, []);
  const updateSequence = useRef(0);
  const pendingPromptRef = useRef(false);
  const [isWindowMaximized, setIsWindowMaximized] = useState(false);
  const [languagePacks, setLanguagePacks] = useState([]);
  const systemPrefersDark = useSystemThemePreference();
  const activeThemeClass = resolveThemeClass(boot?.settings || { theme: 'system' }, systemPrefersDark);
  useDocumentThemeSync(activeThemeClass);

  function refreshUpdateStatus(isDisposed) {
    const request = updateSequence.current;
    return queueUpdate(async () => {
      // 后台更新检查只记录状态，真正的提示延后到主界面可见时展示，避免自启动静默模式打断用户。
      // Background update checks only store status, and prompts are delayed until the main UI is visible so startup Lite mode stays silent.
      if (isDisposed() || request !== updateSequence.current || mainHiddenRef.current || document.hidden) return;
      const persisted = await api.getUpdateStatus();
      if (request !== updateSequence.current || !persisted) return;
      if (persisted.prompt_on_main_open) pendingPromptRef.current = true;
      if (isDisposed()) return;
      setUpdateStatus((current) => ({ ...(current || {}), ...(persisted || {}), prompt_on_main_open: false }));
      if (pendingPromptRef.current && !mainHiddenRef.current && !document.hidden) {
        pendingPromptRef.current = false;
        setUpdateDialogOpen(true);
      }
    }).catch((error) => console.error('ClipAnchor update status refresh failed:', error));
  }

  useEffect(() => {
    let disposed = false;
    let bootSequence = 0;
    let latestSettings;
    const refreshUpdate = () => refreshUpdateStatus(() => disposed);
    const showActionError = (event) => setActionError(String(event.detail || 'Operation failed.'));
    const requiredLanguageMessages = getReferenceMessages('en');
    const refreshLanguagePacks = () => api.listLanguagePacks(requiredLanguageMessages).then((packs) => {
      if (!disposed) setLanguagePacks(Array.isArray(packs) ? packs : []);
    }).catch(console.error);
    const refreshHistory = () => setRefreshKey((value) => value + 1);
    async function refreshBoot(waking) {
      const request = ++bootSequence;
      const updateRequest = updateSequence.current;
      try {
        const [payload] = await Promise.all([api.bootstrap(), refreshLanguagePacks()]);
        if (disposed || request !== bootSequence) return;
        const settings = acceptSettings(latestSettings, payload.settings);
        setBoot((current) => ({ ...payload, settings: acceptSettings(current?.settings, settings) }));
        if (waking) refreshHistory();
        if (updateRequest === updateSequence.current) refreshUpdate();
      } catch (error) {
        if (disposed || request !== bootSequence) return;
        console.error(waking ? 'ClipAnchor wake refresh failed:' : 'ClipAnchor initialization failed:', error);
        setBootError(String(error));
      }
    }

    const subscriptions = [];
    function subscribe(name, handler) {
      subscriptions.push(listen(name, (event) => {
        if (!disposed) handler(event);
      }).catch(console.error));
    }
    window.addEventListener('clipanchor-action-error', showActionError);
    document.addEventListener('visibilitychange', refreshUpdate);
    subscribe('history-updated', refreshHistory);
    subscribe('record-updated', refreshHistory);
    subscribe('language-packs-changed', refreshLanguagePacks);
    subscribe('clipanchor-settings-changed', (event) => {
      // 快捷键会直接修改后端设置，因此主窗口必须监听设置广播，确保“基础设置”里的开关实时同步。
      // Shortcuts mutate backend settings directly, so the main window listens for broadcasts to keep Basic Settings switches in sync.
      latestSettings = acceptSettings(latestSettings, event.payload);
      applySettings(latestSettings);
    });
    subscribe('clipanchor-update-status', refreshUpdate);
    subscribe('clipanchor-main-window-hidden', () => {
      mainHiddenRef.current = true;
      window.clearTimeout(liteTimerRef.current);
    });
    subscribe('clipanchor-main-window-activated', (event) => {
      mainHiddenRef.current = false;
      window.clearTimeout(liteTimerRef.current);
      setShortcutActivation(event.payload);
      // 主界面从长时间轻量模式恢复时主动重新拉取基础状态，是为了避免隐藏期间的设置、更新和历史变更让界面停留在旧快照。
      // When the main UI returns from a long Lite-mode session, refreshing bootstrap state prevents settings, update, and history views from showing stale snapshots.
      refreshBoot(true);
    });
    refreshBoot(false);
    return () => {
      disposed = true;
      updateSequence.current += 1;
      window.removeEventListener('clipanchor-action-error', showActionError);
      document.removeEventListener('visibilitychange', refreshUpdate);
      for (const subscription of subscriptions) subscription.then((off) => off?.()).catch(console.error);
    };
  }, []);

  // 主界面失焦超过设定分钟数后自动转入轻量模式；编辑态暂停计时，隐藏事件与重新聚焦立即取消待执行定时。
  // Transition the main window to Lite mode after staying unfocused for the configured minutes; editing suspends the timer, while hide and focus cancel it.
  useEffect(() => {
    if (!autoLite || editing) return;
    const cancelTimer = () => window.clearTimeout(liteTimerRef.current);
    const onBlur = () => {
      if (mainHiddenRef.current) return;
      cancelTimer();
      liteTimerRef.current = window.setTimeout(() => {
        api.closeMainWindow('lite').catch((error) => setActionError(String(error)));
      }, liteMinutes * 60_000);
    };
    window.addEventListener('focus', cancelTimer);
    window.addEventListener('blur', onBlur);
    return () => {
      cancelTimer();
      window.removeEventListener('focus', cancelTimer);
      window.removeEventListener('blur', onBlur);
    };
  }, [autoLite, liteMinutes, editing]);

  useEffect(() => {
    let disposed = false;
    let resizeTimer = 0;
    const appWindow = getCurrentWindow();

    async function syncWindowMaximizedState() {
      try {
        const maximized = await appWindow.isMaximized();
        if (!disposed) setIsWindowMaximized(Boolean(maximized));
      } catch (error) {
        // 当桌面 API 在极少数运行时不可用时，使用视口尺寸兜底，避免最大化后仍保留透明圆角露出桌面。
        // When the desktop API is unavailable in rare runtimes, viewport size is a fallback so maximized windows do not keep transparent rounded corners.
        const nearFullScreen = window.innerWidth >= window.screen.availWidth - 2 && window.innerHeight >= window.screen.availHeight - 2;
        if (!disposed) setIsWindowMaximized(nearFullScreen);
      }
    }

    function scheduleWindowStateSync() {
      window.clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(syncWindowMaximizedState, 40);
    }

    syncWindowMaximizedState();
    window.addEventListener('resize', scheduleWindowStateSync);
    const resizedUnlistenPromise = typeof appWindow.onResized === 'function'
      ? appWindow.onResized(scheduleWindowStateSync).catch(() => null)
      : Promise.resolve(null);
    return () => {
      disposed = true;
      window.clearTimeout(resizeTimer);
      window.removeEventListener('resize', scheduleWindowStateSync);
      resizedUnlistenPromise.then((unlisten) => { if (unlisten) unlisten(); }).catch(() => {});
    };
  }, []);

  useEffect(() => {
    const linuxHandoff = updateStatus?.status === 'installing' && updateStatus.message === 'linux_auto_install_started';
    if (!updateDialogOpen || (!linuxHandoff && !['checking', 'downloading'].includes(updateStatus?.status))) return undefined;
    // 更新请求由后端后台线程执行，前端轮询状态文件是为了不阻塞 UI，同时让检查和下载阶段保持可见。
    // Update work runs in a backend thread; polling the status file keeps the UI responsive while checking and downloading stay visible.
    let disposed = false;
    let polling = false;
    const timer = window.setInterval(async () => {
      if (polling || disposed || mainHiddenRef.current || document.hidden) return;
      polling = true;
      await refreshUpdateStatus(() => disposed);
      polling = false;
    }, 900);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [updateDialogOpen, updateStatus?.status, updateStatus?.message]);

  useEffect(() => {
    function handleCommandW(event) {
      const key = String(event.key || '').toLowerCase();
      if (!event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || key !== 'w') return;
      // macOS 的 Command+W 是关闭当前窗口的系统习惯；这里将它固定为隐藏主界面，保留后台监听、托盘和全局快捷键。
      // Command+W is the macOS convention for closing the current window; ClipAnchor maps it to hiding the main UI while keeping monitoring, tray, and shortcuts alive.
      event.preventDefault();
      event.stopPropagation();
      api.closeMainWindow('regular').catch((error) => console.error('ClipAnchor Command+W hide failed:', error));
    }
    window.addEventListener('keydown', handleCommandW, true);
    return () => {
      window.removeEventListener('keydown', handleCommandW, true);
    };
  }, []);

  const locale = boot?.settings.locale ?? 'auto';
  const t = useMemo(() => createTranslator(locale, languagePacks), [locale, languagePacks]);
  if (!boot) {
    return (
      <main className={`boot-screen ${activeThemeClass}`}>
        <div className="boot-orbit">
          <span />
          <Sparkles size={30} />
        </div>
        <p>ClipAnchor</p>
        {bootError ? (
          <div className="boot-error" role="alert">
            <p>{bootError}</p>
            <button className="primary-button" onClick={() => window.location.reload()}>{t('retry')}</button>
          </div>
        ) : null}
      </main>
    );
  }

  const themeClass = activeThemeClass;
  const uiScale = Math.min(2, Math.max(0.5, Number(boot.settings.ui_scale_percent || 100) / 100));
  const motionClass = boot.settings.animation_mode === 'performance' ? 'motion-performance' : 'motion-elegant';
  const isDark = themeClass === 'theme-dark';

  async function toggleTheme() {
    // 主题切换直接写入共享设置，是为了让主窗口、弹窗和下次启动保持同一套视觉状态。
    // Theme changes are persisted through shared settings so the main window, popups, and next launch keep one visual state.
    const nextTheme = isDark ? 'light' : 'dark';
    try {
      applySettings(await api.saveSettings({ theme: nextTheme }));
      setActionError('');
    } catch (error) {
      setActionError(String(error));
    }
  }

  async function checkUpdate() {
    const updateBusy = ['checking', 'downloading', 'installing'].includes(updateStatus?.status);
    if (updateBusy) {
      // 连续点击只重新打开当前进度，而不再发送新请求，是为了与后端单飞锁共同阻断重复检查和重复下载。
      // Repeated clicks only reopen the current progress instead of issuing another request, complementing the backend single-flight guard against duplicate checks and downloads.
      setUpdateDialogOpen(true);
      return;
    }
    // 手动检查先打开进度页，是为了让网络慢或 GitHub 响应慢时用户也能明确知道按钮已经生效。
    // Manual checks open the progress page first so users know the click worked even when network or GitHub responses are slow.
    const request = ++updateSequence.current;
    pendingPromptRef.current = false;
    setUpdateStatus({ status: 'checking', service_enabled: true, prompt_on_main_open: false, attention_required: false, current_version: updateStatus?.current_version || '' });
    setUpdateDialogOpen(true);
    try {
      const status = await queueUpdate(() => api.checkUpdate('manual'));
      if (request === updateSequence.current) setUpdateStatus(status);
    } catch (error) {
      if (request !== updateSequence.current) return;
      console.error('ClipAnchor update check failed:', error);
      // 手动检查窗口已经可见，因此错误无需写入下次启动提示位，否则会把一次网络错误变成重复弹窗。
      // The manual-check window is already visible, so an error must not set a next-launch prompt bit that would turn one network failure into repeated dialogs.
      setUpdateStatus({ status: 'update_failed', update_failed: true, attention_required: false, prompt_on_main_open: false, message: String(error) });
    }
  }

  async function dismissUpdateDialog() {
    const request = ++updateSequence.current;
    pendingPromptRef.current = false;
    setUpdateDialogOpen(false);
    try {
      // 关闭更新弹窗时同步清除后端提示位，是为了避免同一条检查结果在下一次打开主界面时再次弹出。
      // Closing the update dialog also clears the backend prompt flag so the same check result does not pop up again on the next main-window open.
      const status = await queueUpdate(() => api.dismissUpdatePrompt());
      if (request === updateSequence.current) setUpdateStatus(status);
    } catch (error) {
      console.error('ClipAnchor update prompt dismiss failed:', error);
    }
  }

  async function installUpdate() {
    if (updateAction(updateStatus) === 'download') {
      try { await api.openUpdateDownload(); }
      catch (error) { setActionError(String(error)); }
      return;
    }
    // 安装按钮只调用后端统一入口，是为了避免前端按平台拼接安装命令导致 Windows、macOS、Linux 行为分叉。
    // The install button calls one backend entry so the frontend does not duplicate platform-specific installer commands.
    const request = ++updateSequence.current;
    pendingPromptRef.current = false;
    setUpdateStatus((current) => ({ ...(current || {}), status: 'installing' }));
    try {
      const status = await queueUpdate(() => api.installDownloadedUpdate());
      if (request !== updateSequence.current) return;
      setUpdateStatus(status);
      setUpdateDialogOpen(status?.status === 'update_failed' || (status?.status === 'installing' && status?.message === 'linux_auto_install_started'));
    } catch (error) {
      if (request !== updateSequence.current) return;
      console.error('ClipAnchor install handoff failed:', error);
      setUpdateStatus((current) => ({ ...(current || {}), status: 'update_failed', update_failed: true, attention_required: true, message: String(error) }));
    }
  }

  async function quitApp() {
    // 侧边栏退出是明确的一键退出入口，不再弹出二次确认，避免用户误以为按钮无效。
    // The sidebar exit is an explicit quit action, so it skips a second confirmation that could make the button feel broken.
    try {
      await api.quitApp();
    } catch (error) {
      setActionError(String(error));
    }
  }

  const isMacOS = boot.capabilities.platform === 'macos';
  const quickEntrySupported = isMacOS || boot.capabilities.platform === 'windows';
  const hideAfterCopy = boot.settings.after_copy_behavior === 'hide'
    || (boot.settings.after_copy_behavior === 'smart' && shortcutActivation);
  const privacyMode = boot.settings.privacy_filter_mode === 'light' ? 'light' : 'off';
  const privacyStatus = privacyMode === 'off' ? t('privacyOff') : `${t('privacyOn')} · ${t('privacyLightMode')}`;
  const pinRunning = !boot.settings.clipboard_paused && boot.settings.pin_service_enabled;
  // 侧边栏快捷键徽标只在后端声明支持时显示，并使用平台化键名，避免 Linux 暴露无效入口或 macOS 用户误认 Ctrl。
  // The sidebar shortcut badge appears only when the backend declares support and uses platform-aware labels, avoiding an invalid Linux entry and Ctrl confusion on macOS.
  const globalShortcutsSupported = boot.capabilities?.global_shortcuts_supported !== false;
  const pinServiceShortcutTokens = globalShortcutsSupported
    ? shortcutDisplayTokens(boot.settings.shortcuts?.toggle_pin_service || 'Ctrl+Shift+P')
    : [];

  return (
    <main className={`app-shell codex-shell ${isMacOS ? 'platform-macos' : ''} ${themeClass} ${motionClass} ${isWindowMaximized ? 'window-maximized' : ''}`} style={{ '--ui-scale': uiScale }}>
      <header className="native-titlebar" data-tauri-drag-region>
        <div className="native-titlebar-drag" data-tauri-drag-region />
        <div className="titlebar-content" ref={setTitlebarContent} data-tauri-drag-region>
          {tab === 'settings' && <h1 className="settings-title">{t('settingsTitle')}</h1>}
        </div>
        {!isMacOS && <AppTitlebar t={t} isWindowMaximized={isWindowMaximized} />}
      </header>
      <section className="codex-frame">
        <aside className="codex-sidebar">
          <div className="brand-lockup">
            <div className="brand-mark"><img src={appIcon} alt="ClipAnchor" /></div>
            <div>
              <strong>ClipAnchor</strong>
              <span>{t('portableNative')}</span>
            </div>
          </div>

          <nav className="rail-tabs" aria-label="Primary navigation">
            <button className={tab === 'clipboard' ? 'active' : ''} onClick={() => setTab('clipboard')}>
              <ClipboardList size={17} />
              <span>{t('clipboard')}</span>
            </button>
            <button className={tab === 'favorites' ? 'active' : ''} onClick={() => setTab('favorites')}>
              <Star size={17} />
              <span>{t('favoritesNav')}</span>
            </button>
            {quickEntrySupported && (
              <button className={tab === 'quick-entry' ? 'active' : ''} onClick={() => setTab('quick-entry')}>
                <TextCursorInput size={17} />
                <span>{t('quickEntryTitle')}</span>
              </button>
            )}
            <button className={tab === 'settings' ? 'active' : ''} onClick={() => { setFocusQuickShortcut(false); setTab('settings'); }}>
              <Settings size={17} />
              <span>{t('settings')}</span>
            </button>
          </nav>

          <div className="status-card">
            <div className="status-row">
              <Activity size={16} />
              <span>{boot.settings.clipboard_paused ? t('clipboardPaused') : t(pinRunning ? 'pinRunning' : 'pinPaused')}</span>
              <i className={pinRunning ? 'status-dot on' : 'status-dot'} />
            </div>
            <p>{privacyStatus}</p>
          </div>

          <div className="sidebar-footer">
            {globalShortcutsSupported ? (
              <div className="shortcut-hint">{pinServiceShortcutTokens.map((token) => <kbd key={token}>{token}</kbd>)}<span>{t('pinService')}</span></div>
            ) : null}
            <div className="sidebar-action-row">
              <button className="square-icon-button" onClick={toggleTheme} title={isDark ? t('light') : t('dark')} aria-label={isDark ? t('light') : t('dark')}>
                {isDark ? <Sun size={17} /> : <Moon size={17} />}
              </button>
              <button className={`square-icon-button update-check-button ${updateStatus?.attention_required ? 'has-update-attention' : ''}`} onClick={checkUpdate} title={t('checkUpdate')} aria-label={t('checkUpdate')}>
                <RefreshCw size={17} />
                {updateStatus?.attention_required ? <span className="update-attention-dot" aria-hidden="true" /> : null}
              </button>
              <button className="square-icon-button danger-exit" onClick={quitApp} title={t('quitApp')} aria-label={t('quitApp')}>
                <LogOut size={17} />
              </button>
            </div>
          </div>
        </aside>

        <section className="codex-main">
          <div className="content-surface">
            {(boot.startup_issues || []).map((issue, index) => <RuntimeWarning key={index}>{issue}</RuntimeWarning>)}
            {boot.settings.credential_warning ? <RuntimeWarning>{credentialWarning(t, boot.settings)}</RuntimeWarning> : null}
            {actionError ? (
              <RuntimeWarning error>
                {actionError}
                <button type="button" className="icon-action" onClick={() => setActionError('')} aria-label={t('close')}><X size={14} /></button>
              </RuntimeWarning>
            ) : null}
            {tab === 'quick-entry' ? (
              <QuickEntryPage
                t={t}
                titlebarContent={titlebarContent}
                isMacOS={isMacOS}
                shortcut={boot.settings.shortcuts?.quick_entry}
                onOpenShortcut={() => { setFocusQuickShortcut(true); setTab('settings'); }}
                onEditingChange={setEditing}
              />
            ) : tab === 'clipboard' || tab === 'favorites' ? (
              <ClipboardPage
                t={t}
                refreshKey={refreshKey}
                mode={tab}
                quickEntrySupported={quickEntrySupported}
                titlebarContent={titlebarContent}
                updateDialogOpen={updateDialogOpen}
                hideAfterCopy={hideAfterCopy}
                onEditingChange={setEditing}
              />
            ) : (
              <SettingsPage t={t} boot={boot} focusQuickShortcut={focusQuickShortcut} onBootChange={setBoot} onEditingChange={setEditing} updateStatus={updateStatus} onCheckUpdate={checkUpdate} languagePacks={languagePacks} onLanguagePacksChange={setLanguagePacks} />
            )}
          </div>
        </section>
      </section>
      {updateDialogOpen ? <UpdateStatusDialog t={t} status={updateStatus} onClose={dismissUpdateDialog} onInstall={installUpdate} /> : null}
    </main>
  );
}
