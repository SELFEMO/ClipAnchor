import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { CornerDownLeft, TextCursorInput } from 'lucide-react';
import { api } from '../api.js';
import { createTranslator, detectSystemLanguageCode } from '../i18n.js';
import { resolveThemeClass, useDocumentThemeSync, useSystemThemePreference } from '../theme.js';

const navigationKeys = ['ArrowUp', 'ArrowDown', 'Enter', 'Escape'];

export default function QuickEntryWindow() {
  const [panel, setPanel] = useState(null);
  const [selected, setSelected] = useState(0);
  const [feedback, setFeedback] = useState(null);
  const selectedIndex = useRef(0);
  const navigate = useRef(null);
  const committing = useRef(false);
  const shell = useRef(null);
  const list = useRef(null);
  const preview = useRef(null);
  const prefersDark = useSystemThemePreference();
  const theme = resolveThemeClass(panel || {}, prefersDark);
  useDocumentThemeSync(theme);

  // 先订阅后端键盘导航事件再拉取面板快照；默认选中项按配置偏移到快捷短语区或回退首条最近剪贴板。
  // Subscribe to backend keyboard navigation events before fetching the panel snapshot; default selection offsets into snippets per setting or falls back to the first recent clip.
  useEffect(() => {
    let active = true;
    let unlisten;
    listen('quick-entry:navigate', ({ payload }) => {
      if (active && navigationKeys.includes(payload)) navigate.current?.(payload);
    }).then((remove) => {
      if (!active) return remove();
      unlisten = remove;
      return api.getQuickEntryPanel(detectSystemLanguageCode());
    }).then((snapshot) => {
      if (!active) return;
      const { recent, entries, quick_entry_default_selection: position } = snapshot;
      const useSnippet = entries.length > 0 && (position !== 0 || !recent.length);
      selectedIndex.current = useSnippet
        ? recent.length + (position >= 1 && position <= entries.length ? position - 1 : 0)
        : 0;
      setSelected(selectedIndex.current);
      setFeedback(snapshot.feedback);
      setPanel(snapshot);
    }).catch(() => {
      if (active) void finish();
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const items = panel ? [...panel.recent, ...panel.entries] : [];
  const t = useMemo(() => {
    if (!panel) return null;
    const code = panel.locale === 'auto' ? detectSystemLanguageCode() : panel.locale;
    return createTranslator(code, panel.messages ? [{ code, messages: panel.messages }] : []);
  }, [panel]);

  async function finish(item) {
    if (committing.current && !feedback) return;
    committing.current = true;
    try {
      if (!item) {
        await api.cancelQuickEntry();
        return;
      }
      const result = await api.selectQuickEntry(item.id);
      if (!result.pasted && navigate.current) setFeedback(result.message);
    } catch {
      committing.current = false;
    }
  }

  function handleKey(key) {
    if (key === 'Escape') return void finish();
    if (committing.current || feedback || !items.length) return;
    if (key === 'Enter') return void finish(items[selectedIndex.current]);
    const step = key === 'ArrowDown' ? 1 : -1;
    selectedIndex.current = Math.max(0, Math.min(items.length - 1, selectedIndex.current + step));
    setSelected(selectedIndex.current);
  }

  useLayoutEffect(() => {
    navigate.current = handleKey;
    return () => { navigate.current = null; };
  });

  useLayoutEffect(() => {
    if (panel && !panel.non_activating) (list.current || shell.current).focus({ preventScroll: true });
  }, [panel, feedback]);

  useLayoutEffect(() => {
    if (!list.current) return;
    list.current.children[selected].scrollIntoView({ block: 'nearest' });
    preview.current.scrollTop = 0;
  }, [panel, selected]);

  if (!panel) return null;

  return (
    <main ref={shell} className={`quick-entry-window ${theme}`} tabIndex={-1}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || !navigationKeys.includes(event.key)) return;
        event.preventDefault();
        handleKey(event.key);
      }}>
      {feedback ? (
        <p className="quick-entry-status" role="status">
          {t(feedback).replace('{shortcut}', /Mac/i.test(navigator.platform) ? '⌘V' : 'Ctrl+V')}
        </p>
      ) : (
        <>
          <header id="quick-entry-title"><TextCursorInput size={15} />{t('quickEntryTitle')}</header>
          {items.length ? (
            <>
              <div className="quick-entry-options scroll-area" ref={list} role="listbox" tabIndex={0}
                aria-labelledby="quick-entry-title" aria-activedescendant={`choice-${selected}`}
                style={{ height: panel.visible_rows * 32 }}>
                {items.map((item, index) => {
                  const lines = item.text.split(/\r\n?|\n/);
                  const first = lines.find((line) => line.trim());
                  return (
                    <button key={index < panel.recent.length ? `recent-${item.id}` : `entry-${item.id}`} id={`choice-${index}`} role="option" aria-selected={selected === index}
                      tabIndex={-1} onMouseDown={(event) => event.preventDefault()} onClick={() => finish(item)}>
                      <span className="quick-entry-source">
                        {index < panel.recent.length ? t('quickEntryRecent') : String(item.position).padStart(2, '0')}
                      </span>
                      <span className="quick-entry-line">{first || t('quickEntryBlank')}</span>
                      {lines.length > 1 && <small>{t('quickEntryLines').replace('{count}', lines.length)}</small>}
                      {selected === index && <CornerDownLeft size={14} aria-hidden="true" />}
                    </button>
                  );
                })}
              </div>
              <div className="quick-entry-preview scroll-area" ref={preview}>{items[selected].text}</div>
              <footer>{t('quickEntryKeys')}<span>{selected + 1} / {items.length}</span></footer>
            </>
          ) : <p className="quick-entry-status" role="status">{t('quickEntryEmpty')}</p>}
        </>
      )}
    </main>
  );
}
