import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { CheckCircle2, FolderOpen, X } from 'lucide-react';
import { api } from '../api.js';
import appIcon from '../assets/clipanchor-icon.png';
import { createTranslator, detectSystemLanguageCode } from '../i18n.js';
import { createMutationQueue } from '../settingsState.js';
import { formatShortcutForDisplay } from '../shortcutDisplay.js';
import { resolveThemeClass, useDocumentThemeSync, useSystemThemePreference } from '../theme.js';

export default function AccessibilityGuideWindow() {
  const [guide, setGuide] = useState(null);
  const [error, setError] = useState('');
  const [pollError, setPollError] = useState('');
  const [queueRegion] = useState(createMutationQueue);
  const mounted = useRef(false);
  const icon = useRef(null);
  const theme = resolveThemeClass(guide || {}, useSystemThemePreference());
  useDocumentThemeSync(theme);

  function reportError(reason) {
    if (mounted.current) setError(String(reason));
  }

  // 未获得辅助功能权限时每秒轮询状态，并在旧版 macOS 面板下把图标区域坐标同步给原生拖拽桥接层。
  // Poll accessibility trust every second until granted, and sync the app icon bounding box to the native drag bridge on legacy macOS panes.
  useEffect(() => {
    let active = true;
    mounted.current = true;
    let timer;
    function poll() {
      api.isAccessibilityTrusted().then((trusted) => {
        if (!active) return;
        setPollError('');
        if (trusted) setGuide((current) => ({ ...current, trusted }));
        else timer = window.setTimeout(poll, 1000);
      }).catch((reason) => {
        if (!active) return;
        setPollError(String(reason));
        timer = window.setTimeout(poll, 1000);
      });
    }
    api.getAccessibilityGuide(detectSystemLanguageCode()).then((snapshot) => {
      if (!active) return;
      setGuide(snapshot);
      if (!snapshot.trusted) timer = window.setTimeout(poll, 1000);
    }).catch((reason) => { if (active) reportError(reason); });
    return () => {
      active = false;
      mounted.current = false;
      window.clearTimeout(timer);
    };
  }, []);

  const legacy = guide?.pane === 'accessibility' || guide?.pane === 'device_control';
  const draggable = legacy && guide.has_bundle && !guide.trusted;
  useLayoutEffect(() => {
    if (!draggable) return;
    let active = true;
    let pending = false;
    const syncRegion = () => {
      if (pending) return;
      pending = true;
      queueRegion(() => {
        pending = false;
        if (!active) return;
        const { left, top, width, height } = icon.current.getBoundingClientRect();
        return api.setAccessibilityDragRegion([left, top, width, height]);
      }).catch((reason) => { if (active) reportError(reason); });
    };
    const observer = new ResizeObserver(syncRegion);
    observer.observe(icon.current);
    window.addEventListener('resize', syncRegion);
    return () => {
      active = false;
      observer.disconnect();
      window.removeEventListener('resize', syncRegion);
      queueRegion(() => api.setAccessibilityDragRegion(null)).catch(reportError);
    };
  }, [draggable, queueRegion]);

  const t = useMemo(() => {
    const code = guide?.locale && guide.locale !== 'auto' ? guide.locale : detectSystemLanguageCode();
    const translate = createTranslator(code, guide?.messages ? [{ code, messages: guide.messages }] : []);
    return (name) => translate('accessibilityGuide' + name);
  }, [guide?.locale, guide?.messages]);
  const close = () => getCurrentWindow().close().catch(reportError);
  const trusted = guide?.trusted;
  return (
    <main className={`access-guide ${theme}`}>
      <header>
        <div className="access-guide-title" onMouseDown={(event) => {
          if (event.button === 0) getCurrentWindow().startDragging().catch(reportError);
        }}>
          <img src={appIcon} alt="" draggable={false} width="26" height="26" />
          ClipAnchor
          {guide && <span role="status" className={trusted ? 'granted' : ''}>{t(trusted ? 'Granted' : 'Waiting')}</span>}
        </div>
        <button aria-label={t('Close')} onClick={close}><X size={16} /></button>
      </header>
      <section className="access-guide-body scroll-area">
        {guide && <>
          <h2>{t(trusted ? 'Try' : 'Title')}</h2>
          <p>{t(trusted ? 'Use' : 'Purpose')}</p>
          {trusted ? (
            <div className="access-guide-card">
              <CheckCircle2 size={20} />
              <kbd>{formatShortcutForDisplay(guide.shortcut)}</kbd>
              <p>{t(guide.pane === 'system_override' ? 'Limited' : 'Paste')}</p>
            </div>
          ) : (
            <div className="access-guide-card">
              <strong>{t('Pane_' + guide.pane)}</strong>
              <p>{t(legacy ? 'Enable' : 'Select')}</p>
              {!guide.has_bundle && <p>{t('Development')}</p>}
              {legacy && guide.has_bundle && <p>{t('Missing')}</p>}
              {!legacy && guide.has_bundle && <p>{t('Browse')}</p>}
              {!legacy && <p>{t('Targets')}</p>}
              <button onClick={() => api.showAccessibilityApp().catch(reportError)}>
                <FolderOpen size={15} />{t('Finder')}
              </button>
            </div>
          )}
        </>}
        {(error || pollError) && <p role="alert">{error || pollError}</p>}
      </section>
      {draggable && (
        <div className="access-guide-drag">
          <img ref={icon} src={appIcon} alt="ClipAnchor.app" draggable={false} width="40" height="40" />
          <strong>{t('Drag')}</strong>
        </div>
      )}
      <footer>
        <p>{t(trusted ? 'CloseHint' : 'LaterHint')}</p>
        <button onClick={close}>{t(trusted ? 'Done' : 'Later')}</button>
      </footer>
    </main>
  );
}
