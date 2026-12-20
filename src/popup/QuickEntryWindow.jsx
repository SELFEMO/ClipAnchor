import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { Check, Clock, TextCursorInput } from 'lucide-react';
import { api } from '../api.js';
import { createTranslator, detectSystemLanguageCode } from '../i18n.js';
import { resolveThemeClass, useDocumentThemeSync, useSystemThemePreference } from '../theme.js';

const LEAVE_MS = 80;
const PANEL_NAVIGATION_KEYS = ['ArrowUp', 'ArrowDown', 'Enter', 'Escape'];

export default function QuickEntryWindow() {
  const [panel, setPanel] = useState(null);
  const [failed, setFailed] = useState(false);
  const [copied, setCopied] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [selected, setSelected] = useState(0);
  const shellRef = useRef(null);
  const listRef = useRef(null);
  const committingRef = useRef(false);
  const selectedRef = useRef(0);
  const keyHandlerRef = useRef(null);
  const systemPrefersDark = useSystemThemePreference();
  const themeClass = resolveThemeClass(panel || { theme: 'system' }, systemPrefersDark);
  useDocumentThemeSync(themeClass);

  useEffect(() => {
    let active = true;
    let unlisten;
    // 先订阅原生导航，再请求显示数据，键盘可操作时无需让浮窗取得焦点。
    // Subscribe to native navigation before loading the panel so its keys work without giving it focus.
    listen('quick-entry:navigate', ({ payload }) => {
      if (active && PANEL_NAVIGATION_KEYS.includes(payload)) {
        keyHandlerRef.current?.({ key: payload, preventDefault() {} });
      }
    }).then((removeListener) => {
      if (active) unlisten = removeListener;
      else removeListener();
    }).catch((error) => {
      console.error('ClipAnchor Quick Entry navigation listener failed:', error);
    }).then(() => {
      if (active) return api.getQuickEntryPanel(detectSystemLanguageCode());
    }).then((data) => {
      if (active) setPanel(data);
    }).catch((error) => {
      console.error('ClipAnchor Quick Entry initialization failed:', error);
      if (active) setFailed(true);
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!panel?.non_activating) (listRef.current || shellRef.current)?.focus({ preventScroll: true });
  }, [panel, failed]);

  useEffect(() => {
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [panel, selected]);

  const t = createTranslator(panel?.locale || 'auto', panel?.messages ? [{ code: panel.locale, messages: panel.messages }] : []);
  const recent = panel?.recent || [];
  const entries = panel?.entries || [];
  const items = [...recent, ...entries];
  const performance = panel?.animation_mode === 'performance';

  useEffect(() => {
    keyHandlerRef.current = handleKeyDown;
  });

  async function finish(id) {
    if (committingRef.current) return;
    committingRef.current = true;
    // 关闭与粘贴沿用原生会话，淡出期间不会改动目标控件。
    // Keep the native session through the fade so it can close or paste into the original target.
    if (!failed && !performance && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      setLeaving(true);
      await new Promise((resolve) => window.setTimeout(resolve, LEAVE_MS));
    }
    try {
      if (!id) {
        await api.cancelQuickEntry();
        return;
      }
      const outcome = await api.selectQuickEntry(id);
      if (outcome.copied && !outcome.pasted) {
        setLeaving(false);
        setCopied(true);
      }
    } catch (error) {
      console.error('ClipAnchor Quick Entry action failed:', error);
      setLeaving(false);
      setFailed(true);
      committingRef.current = false;
    }
  }

  function handleKeyDown(event) {
    if (event.key === 'Escape') {
      event.preventDefault();
      void finish();
      return;
    }
    if (committingRef.current || failed || !items.length || event.isComposing) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      void finish(items[selectedRef.current].id);
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const step = event.key === 'ArrowDown' ? 1 : -1;
      selectedRef.current = Math.max(0, Math.min(items.length - 1, selectedRef.current + step));
      setSelected(selectedRef.current);
    }
  }

  function renderItem(item, index, isRecent) {
    const firstLine = item.text.split(/\r\n?|\n/, 1)[0];
    return (
      <button
        id={`quick-entry-option-${index}`}
        className="quick-entry-option"
        key={item.id}
        type="button"
        role="option"
        aria-selected={selected === index}
        tabIndex={-1}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => void finish(item.id)}
      >
        {isRecent ? <Clock size={14} aria-hidden="true" /> : <TextCursorInput size={14} aria-hidden="true" />}
        <span>{firstLine.trim() ? firstLine : t('quickEntryBlankLine')}</span>
      </button>
    );
  }

  if (!panel && !failed) return null;

  return (
    <main
      ref={shellRef}
      className={`quick-entry-window ${themeClass} ${performance ? 'motion-performance' : ''} ${leaving ? 'is-leaving' : ''} ${copied ? 'is-feedback' : ''}`}
      style={{ '--quick-entry-visible-rows': panel?.visible_rows || 1, '--quick-entry-leave-ms': `${LEAVE_MS}ms` }}
      tabIndex={-1}
      onKeyDown={handleKeyDown}
    >
      {copied ? (
        <p className="quick-entry-feedback" role="status"><Check size={18} aria-hidden="true" />{t('quickEntryCopied')}</p>
      ) : (
        <>
          <h1 id="quick-entry-window-title"><TextCursorInput size={16} aria-hidden="true" />{t('quickEntryTitle')}</h1>
          {items.length && !failed ? (
            <div
              className="quick-entry-options scroll-area"
              ref={listRef}
              role="listbox"
              aria-labelledby="quick-entry-window-title"
              aria-activedescendant={`quick-entry-option-${selected}`}
              tabIndex={0}
            >
              {recent.length ? <div role="group" aria-label={t('quickEntryRecent')}>{recent.map((item, index) => renderItem(item, index, true))}</div> : null}
              {entries.length ? <div role="group" aria-label={t('quickEntryTitle')}>{entries.map((item, index) => renderItem(item, recent.length + index, false))}</div> : null}
            </div>
          ) : (
            <p className="quick-entry-window-status" role={failed ? 'alert' : 'status'}>{t(failed ? 'quickEntryLoadFailed' : 'quickEntryEmpty')}</p>
          )}
        </>
      )}
    </main>
  );
}
