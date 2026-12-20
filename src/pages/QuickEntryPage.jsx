import { Fragment, useEffect, useRef, useState } from 'react';
import { GripVertical, Pencil, Plus, Save, TextCursorInput, Trash } from 'lucide-react';
import { api } from '../api.js';
import { useTransientScrollbar } from '../useTransientScrollbar.js';
import { SettingsSoftDialog } from './settings/widgets.jsx';

const PANEL_ENTRY_LIMIT = 10;

export default function QuickEntryPage({ t }) {
  const paneRef = useRef(null);
  const editorRef = useRef(null);
  const editorTriggerRef = useRef(null);
  const draggedIdRef = useRef(null);
  useTransientScrollbar(paneRef);
  const [entries, setEntries] = useState(null);
  const [draft, setDraft] = useState(null);
  const [closingDraft, setClosingDraft] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [draggedId, setDraggedId] = useState(null);
  const [dropBefore, setDropBefore] = useState(undefined);
  const editorOpen = Boolean(draft);

  async function refresh() {
    try {
      setEntries(await api.listQuickEntries());
    } catch (error) {
      setError(String(error));
    }
  }

  useEffect(() => {
    let active = true;
    api.listQuickEntries().then((items) => {
      if (active) setEntries(items);
    }).catch((error) => {
      if (active) setError(String(error));
    });
    return () => { active = false; };
  }, []);

  useEffect(() => {
    // 独立层和不滚动的焦点切换能让打开、关闭编辑器时的列表位置保持原样。
    // Use a separate layer and scroll-free focus changes to keep the list in place while editing.
    if (editorOpen) {
      editorRef.current.querySelector('textarea').focus({ preventScroll: true });
    } else {
      editorTriggerRef.current?.focus({ preventScroll: true });
      editorTriggerRef.current = null;
    }
  }, [editorOpen]);

  async function changeEntries(action) {
    setBusy(true);
    setError('');
    try {
      await action();
      await refresh();
      return true;
    } catch (error) {
      setError(String(error));
      return false;
    } finally {
      setBusy(false);
    }
  }

  function openDraft(entry, trigger) {
    editorTriggerRef.current = trigger;
    setError('');
    setDraft(entry);
  }

  function finishDraftClose() {
    setDraft(null);
    setClosingDraft(false);
  }

  function closeDraft() {
    if (editorRef.current?.closest('.motion-performance') || window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      finishDraftClose();
    } else {
      setClosingDraft(true);
    }
  }

  function cancelDraft() {
    if (busy || closingDraft) return;
    setError('');
    closeDraft();
  }

  function onEditorKeyDown(event) {
    if (event.key === 'Escape' && !event.isComposing) {
      event.preventDefault();
      cancelDraft();
    } else if (event.key === 'Tab') {
      const controls = editorRef.current.querySelectorAll('textarea, button:not(:disabled)');
      const first = controls[0];
      const last = controls[controls.length - 1];
      if (event.target === (event.shiftKey ? first : last)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus({ preventScroll: true });
      }
    }
  }

  async function saveDraft(event) {
    event.preventDefault();
    // 只用 trim 判空，提交正文原样保留空格和换行。
    // Trim only to check for blank input so submitted text retains its spaces and line breaks.
    if (!draft.text.trim()) {
      setError(t('textRecordEmpty'));
      return;
    }
    const saved = await changeEntries(() => draft.id
      ? api.updateQuickEntry(draft.id, draft.text)
      : api.createQuickEntry(draft.text));
    if (saved) closeDraft();
  }

  function clearDrag() {
    draggedIdRef.current = null;
    setDraggedId(null);
    setDropBefore(undefined);
  }

  function trackDrop(event, index, dropped) {
    const draggedId = draggedIdRef.current;
    if (!draggedId || busy) return;
    event.preventDefault();
    const originalIndex = entries.findIndex(({ id }) => id === draggedId);
    if (originalIndex === index) {
      if (dropped) clearDrag();
      else setDropBefore(undefined);
      return;
    }
    // 向下拖放到目标之后，向上拖放到目标之前，放在相邻行也能直接换位。
    // Drop after the destination when moving down and before it when moving up, so adjacent rows swap directly.
    const beforeId = entries[index + (originalIndex < index ? 1 : 0)]?.id ?? null;
    if (!dropped) {
      event.dataTransfer.dropEffect = 'move';
      setDropBefore(beforeId);
      return;
    }
    clearDrag();
    void changeEntries(() => api.moveQuickEntry(draggedId, beforeId));
  }

  const deleteDialog = deleteTarget && {
    kind: 'confirm',
    icon: 'warning',
    danger: true,
    title: t('quickEntryDeleteTitle'),
    message: t('quickEntryDeleteConfirm'),
    confirmLabel: t('delete'),
    onConfirm: async () => {
      const deleted = await changeEntries(() => api.deleteQuickEntry(deleteTarget.id));
      if (deleted && draft?.id === deleteTarget.id) setDraft(null);
    }
  };

  return (
    <section className="clipboard-pane scroll-area quick-entry-page" ref={paneRef}>
      <div className="quick-entry-toolbar">
        <p>{t('quickEntryOrderHint')}</p>
        <button className="primary-button" disabled={busy || (entries === null && !error)} onClick={(event) => openDraft({ text: '' }, event.currentTarget)}>
          <Plus size={16} /> {t('quickEntryCreate')}
        </button>
      </div>

      {error && !draft ? <p className="runtime-warning" role="alert">{error}</p> : null}

      {draft ? (
        <div className={`quick-entry-editor-backdrop${closingDraft ? ' is-closing' : ''}`}>
          <form
            ref={editorRef}
            className="quick-entry-editor"
            role="dialog"
            aria-modal="true"
            aria-labelledby="quick-entry-editor-title"
            onSubmit={saveDraft}
            onKeyDown={onEditorKeyDown}
            onAnimationEnd={(event) => {
              if (closingDraft && event.target === event.currentTarget && event.animationName === 'quick-entry-editor-out') {
                finishDraftClose();
              }
            }}
          >
            <label id="quick-entry-editor-title" htmlFor="quick-entry-text">{t(draft.id ? 'quickEntryEdit' : 'quickEntryCreate')}</label>
            {error ? <p className="runtime-warning" role="alert">{error}</p> : null}
            <textarea
              id="quick-entry-text"
              className="text-record-editor"
              readOnly={busy || closingDraft}
              value={draft.text}
              onChange={(event) => setDraft({ ...draft, text: event.target.value })}
              placeholder={t('textRecordPlaceholder')}
            />
            <div className="modal-actions">
              <button type="button" className="soft-button" disabled={busy || closingDraft} onClick={cancelDraft}>{t('cancel')}</button>
              <button className="primary-button" disabled={busy || closingDraft}><Save size={16} /> {t('save')}</button>
            </div>
          </form>
        </div>
      ) : null}

      {entries?.length === 0 && !draft ? (
        <div className="empty-state premium-empty"><TextCursorInput size={24} /><strong>{t('quickEntryEmpty')}</strong></div>
      ) : null}
      {entries?.length > 0 ? (
        <ul className="quick-entry-list">
          {entries.map((entry, index) => (
            <Fragment key={entry.id}>
              {index === PANEL_ENTRY_LIMIT ? <li className="quick-entry-divider">{t('quickEntryOverflow')}</li> : null}
              <li
                className={`quick-entry-list-row ${draggedId === entry.id ? 'is-dragging' : ''} ${dropBefore === entry.id ? 'drop-before' : ''} ${dropBefore === null && index === entries.length - 1 ? 'drop-after' : ''}`}
                onDragOver={(event) => trackDrop(event, index, false)}
                onDrop={(event) => trackDrop(event, index, true)}
              >
                <span
                  className="quick-entry-grip"
                  draggable={!busy}
                  title={t('quickEntryDrag')}
                  aria-label={t('quickEntryDrag')}
                  onDragStart={(event) => {
                    // Windows 主窗口允许 WebView 处理 HTML 拖放，记录源行以便紧接着的 dragover 读取。
                    // The Windows main webview handles HTML drops. Record the source for the next dragover immediately.
                    event.dataTransfer.effectAllowed = 'move';
                    event.dataTransfer.setData('text/plain', entry.id);
                    draggedIdRef.current = entry.id;
                    setDraggedId(entry.id);
                  }}
                  onDragEnd={clearDrag}
                >
                  <GripVertical size={17} />
                </span>
                <span className="quick-entry-text" title={entry.text}>{entry.text}</span>
                <button className="icon-action" title={t('quickEntryEdit')} aria-label={t('quickEntryEdit')} disabled={busy} onClick={(event) => openDraft(entry, event.currentTarget)}>
                  <Pencil size={16} />
                </button>
                <button className="icon-action danger-icon" title={t('quickEntryDeleteTitle')} aria-label={t('quickEntryDeleteTitle')} disabled={busy} onClick={() => setDeleteTarget(entry)}>
                  <Trash size={16} />
                </button>
              </li>
            </Fragment>
          ))}
        </ul>
      ) : null}

      <SettingsSoftDialog dialog={deleteDialog} t={t} onClose={() => setDeleteTarget(null)} />
    </section>
  );
}
