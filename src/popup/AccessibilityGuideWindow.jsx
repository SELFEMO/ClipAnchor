import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { CheckCircle2, FolderOpen, X } from 'lucide-react';
import { api } from '../api.js';
import appIcon from '../assets/clipanchor-icon.png';
import { createTranslator, detectSystemLanguageCode } from '../i18n.js';
import { formatShortcutForDisplay } from '../shortcutDisplay.js';
import { resolveThemeClass, useDocumentThemeSync, useSystemThemePreference } from '../theme.js';

export default function AccessibilityGuideWindow() {
  const [guide, setGuide] = useState(null);
  const [error, setError] = useState('');
  const icon = useRef(null);
  const theme = resolveThemeClass(guide || {}, useSystemThemePreference());
  useDocumentThemeSync(theme);

  useEffect(() => {
    let active = true;
    let timer;
    function poll() {
      api.isAccessibilityTrusted().then((trusted) => {
        if (!active) return;
        if (trusted) setGuide((current) => ({ ...current, trusted }));
        else timer = window.setTimeout(poll, 1000);
      }).catch((reason) => setError(String(reason)));
    }
    api.getAccessibilityGuide(detectSystemLanguageCode()).then((snapshot) => {
      if (!active) return;
      setGuide(snapshot);
      if (!snapshot.trusted) timer = window.setTimeout(poll, 1000);
    }).catch((reason) => setError(String(reason)));
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, []);

  const legacy = guide?.pane === 'accessibility' || guide?.pane === 'device_control';
  const draggable = legacy && guide.has_bundle && !guide.trusted;
  useLayoutEffect(() => {
    if (!draggable) return;
    const { left, top, width, height } = icon.current.getBoundingClientRect();
    api.setAccessibilityDragRegion([left, top, width, height]).catch((reason) => setError(String(reason)));
    return () => { void api.setAccessibilityDragRegion(null); };
  }, [draggable]);

  const translate = createTranslator(guide?.locale || detectSystemLanguageCode(),
    guide?.messages ? [{ code: guide.locale, messages: guide.messages }] : []);
  const t = (name) => translate('accessibilityGuide' + name);
  const close = () => getCurrentWindow().close();
  const trusted = guide?.trusted;
  return (
    <main className={`access-guide ${theme}`}>
      <header>
        <div className="access-guide-title" onMouseDown={(event) => {
          if (event.button === 0) void getCurrentWindow().startDragging();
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
              <button onClick={() => api.showAccessibilityApp().catch((reason) => setError(String(reason)))}>
                <FolderOpen size={15} />{t('Finder')}
              </button>
            </div>
          )}
        </>}
        {error && <p role="alert">{error}</p>}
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
