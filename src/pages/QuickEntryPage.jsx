import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { GripVertical, Keyboard, Pencil, Plus, Save, Search, TextCursorInput, Trash, X } from 'lucide-react';
import { api } from '../api.js';
import { createMutationQueue } from '../settingsState.js';
import { formatShortcutForDisplay } from '../shortcutDisplay.js';
import { useTransientScrollbar } from '../useTransientScrollbar.js';
import { SettingsSoftDialog } from './settings/widgets.jsx';

const PANEL_LIMIT = 10;

// 使用原生 <dialog> 承载快捷短语编辑弹窗，在保存进行中禁止 Escape 取消与重复提交。
// Host quick-entry editing in a native <dialog>, blocking Escape cancellation and duplicate submits while saving is in flight.
export function QuickEntryEditor({ t, draft, onCancel, onSaved }) {
  const dialog = useRef(null);
  const [text, setText] = useState(draft.text || '');
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);

  useLayoutEffect(() => {
    const editor = dialog.current;
    editor.showModal();
    return () => editor.close();
  }, []);

  async function save(event) {
    event.preventDefault();
    setSaving(true);
    try {
      const entry = draft.id
        ? await api.updateQuickEntry(draft.id, text)
        : await api.createQuickEntry(text);
      onSaved(entry);
    } catch (error) {
      setError(String(error));
      setSaving(false);
    }
  }

  return (
    <dialog ref={dialog} className="quick-entry-editor" aria-labelledby="quick-entry-editor-title"
      onCancel={(event) => { event.preventDefault(); if (!saving) onCancel(); }}>
      <form className="text-record-modal" onSubmit={save}>
        <div className="modal-head">
          <h2 id="quick-entry-editor-title">{t(draft.id ? 'quickEntryEdit' : 'quickEntryCreate')}</h2>
        </div>
        <div className="text-record-body">
          <textarea className="text-record-editor" aria-labelledby="quick-entry-editor-title"
            value={text} onChange={(event) => setText(event.target.value)} readOnly={saving}
            placeholder={t('quickEntryPlaceholder')} />
          {error && <p className="runtime-warning is-error" role="alert">{error}</p>}
        </div>
        <div className="modal-actions">
          <button type="button" className="soft-button" onClick={onCancel} disabled={saving}>{t('cancel')}</button>
          <button type="submit" className="primary-button" disabled={saving || !text.trim()}>
            <Save size={16} /> {t('save')}
          </button>
        </div>
      </form>
    </dialog>
  );
}

export function QuickEntryNotice({ t, entry, onChange, onMoved }) {
  const [moving, setMoving] = useState(false);
  const [error, setError] = useState('');

  async function promote() {
    setMoving(true);
    setError('');
    try {
      const entries = await api.listQuickEntries();
      if (entries.length >= PANEL_LIMIT) {
        await api.moveQuickEntry(entry.id, entries[PANEL_LIMIT - 1].id);
        onChange({ ...entry, position: PANEL_LIMIT });
      } else {
        onChange(entries.find((item) => item.id === entry.id) || null);
      }
      onMoved?.();
    } catch (error) {
      setError(String(error));
    } finally {
      setMoving(false);
    }
  }

  const overflow = entry.position > PANEL_LIMIT;
  return (
    <div className="quick-entry-notice" role="status">
      {error || (overflow ? t('quickEntrySavedMore') : t('quickEntrySaved').replace('{position}', entry.position))}
      {overflow && <button className="quick-entry-link" disabled={moving} onClick={promote}>{t('quickEntryPromote')}</button>}
      <button className="icon-action" aria-label={t('close')} onClick={() => onChange(null)}><X size={14} /></button>
    </div>
  );
}

export default function QuickEntryPage({ t, titlebarContent, isMacOS, shortcut, onOpenShortcut, onEditingChange }) {
  const bindPane = useTransientScrollbar();
  const queueMove = useMemo(createMutationQueue, []);
  const requestRef = useRef(0);
  const mounted = useRef(false);
  const [entries, setEntries] = useState(null);
  const [query, setQuery] = useState('');
  const [draft, setDraft] = useState(null);
  const [saved, setSaved] = useState(null);
  const [deleteTarget, setDeleteTarget] = useState(null);
  const [error, setError] = useState('');
  const [permissionRequired, setPermissionRequired] = useState(false);
  const [dragged, setDragged] = useState(null);
  const [target, setTarget] = useState(null);
  const term = query.trim().toLowerCase();

  function refresh() {
    if (!mounted.current) return;
    const sequence = ++requestRef.current;
    return api.listQuickEntries().then((next) => {
      if (sequence !== requestRef.current) return;
      setEntries(next);
      setError('');
    }).catch((error) => {
      if (sequence === requestRef.current) setError(String(error));
    });
  }

  useEffect(() => {
    mounted.current = true;
    refresh();
    return () => {
      mounted.current = false;
      requestRef.current += 1;
    };
  }, []);

  useEffect(() => {
    if (!isMacOS) return;
    let disposed = false;
    const checkPermission = () => api.isAccessibilityTrusted()
      .then((trusted) => { if (!disposed) setPermissionRequired(!trusted); })
      .catch((error) => { if (!disposed) setError(String(error)); });
    checkPermission();
    window.addEventListener('focus', checkPermission);
    return () => {
      disposed = true;
      window.removeEventListener('focus', checkPermission);
    };
  }, [isMacOS]);

  useEffect(() => {
    if (!draft) return;
    onEditingChange(true);
    return () => onEditingChange(false);
  }, [draft, onEditingChange]);

  function openEditor(entry) {
    setSaved(null);
    setDraft(entry);
  }

  function clearDrag() {
    setDragged(null);
    setTarget(null);
  }

  // 向下移动时目标槽位包含自身占位，因此需偏移 +1 以得到后端期望的插入锚点 beforeId。
  // Moving downward accounts for the dragged item's own slot, offsetting by +1 to compute the backend's expected beforeId anchor.
  function move(entry, position) {
    if (entry.position === position) return;
    const before = entries[position - 1 + (entry.position < position ? 1 : 0)];
    return queueMove(async () => {
      await api.moveQuickEntry(entry.id, before?.id ?? null);
      if (!mounted.current) return;
      setSaved(entry.position > PANEL_LIMIT && position === PANEL_LIMIT ? { ...entry, position } : null);
      await refresh();
    }).catch((error) => {
      if (mounted.current) setError(String(error));
    });
  }

  const deleteDialog = deleteTarget && {
    kind: 'confirm',
    icon: 'warning',
    danger: true,
    title: t('quickEntryDelete'),
    message: t('quickEntryDeleteConfirm'),
    confirmLabel: t('delete'),
    onConfirm: async () => {
      await api.deleteQuickEntry(deleteTarget.id);
      setSaved(null);
      refresh();
    }
  };

  function row(entry) {
    const { id, position, text } = entry;
    const lines = text.split(/\r\n?|\n/).filter((line) => line.trim());
    const overflow = position > PANEL_LIMIT;
    const drop = target === position && dragged && dragged !== entry
      ? (dragged.position < position ? 'drop-after' : 'drop-before') : '';
    return (
      <article key={id} className={`history-item quick-entry-row ${drop} ${dragged === entry ? 'is-dragging' : ''}`}
        onDragOver={(event) => {
          if (!dragged || term) return;
          event.preventDefault();
          event.dataTransfer.dropEffect = 'move';
          setTarget(position);
        }}
        onDrop={(event) => {
          if (!dragged || term) return;
          event.preventDefault();
          clearDrag();
          void move(dragged, position);
        }}>
        {!term && (
          <button type="button" className="quick-entry-grip" draggable title={t('quickEntryDrag')} aria-label={t('quickEntryDrag')}
            onDragStart={(event) => {
              event.dataTransfer.effectAllowed = 'move';
              event.dataTransfer.setData('text/plain', id);
              setDragged(entry);
            }}
            onDragEnd={clearDrag}
            onKeyDown={(event) => {
              if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
              event.preventDefault();
              const next = position + (event.key === 'ArrowUp' ? -1 : 1);
              if (next >= 1 && next <= entries.length) void move(entry, next);
            }}>
            <GripVertical size={17} />
          </button>
        )}
        <span className="quick-entry-position">{overflow ? '—' : String(position).padStart(2, '0')}</span>
        <button className="quick-entry-copy" onClick={() => openEditor(entry)} title={text}>
          <strong>{lines[0]}</strong>
          {lines.length > 1 && <small>{lines.slice(1).join(' ')}</small>}
        </button>
        {overflow && <button className="quick-entry-link" onClick={() => move(entry, PANEL_LIMIT)}>{t('quickEntryPromote')}</button>}
        <button className="icon-action" title={t('quickEntryEdit')} aria-label={t('quickEntryEdit')} onClick={() => openEditor(entry)}>
          <Pencil size={16} />
        </button>
        <button className="icon-action danger-icon" title={t('quickEntryDelete')} aria-label={t('quickEntryDelete')} onClick={() => setDeleteTarget(entry)}>
          <Trash size={16} />
        </button>
      </article>
    );
  }

  const matches = entries?.filter(({ text }) => text.toLowerCase().includes(term)) || [];
  const panel = matches.filter(({ position }) => position <= PANEL_LIMIT);
  const more = matches.filter(({ position }) => position > PANEL_LIMIT);
  const create = () => openEditor({ text: '' });

  return (
    <section className="clipboard-pane scroll-area quick-entry-page" ref={bindPane}>
      {titlebarContent && createPortal(
        <>
          <label className="history-search-field">
            <Search size={18} />
            <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder={t('quickEntrySearch')} />
          </label>
          <button className="soft-button add-text-button" onClick={create}><Plus size={16} /> {t('quickEntryCreate')}</button>
        </>, titlebarContent
      )}
      <div className="clipboard-hero compact-history-hero">
        <div>
          <h1>{t('quickEntryTitle')}</h1>
          <p>{t('quickEntryHint')}</p>
        </div>
        <button className="soft-button" onClick={onOpenShortcut} title={t('shortcuts')}>
          <Keyboard size={16} /><kbd>{formatShortcutForDisplay(shortcut)}</kbd>
        </button>
      </div>
      {permissionRequired && (
        <div className="runtime-warning">
          {t('quickEntryPermissionRequired')}
          <button className="quick-entry-link" onClick={() => api.openQuickEntryAccessibility().catch((error) => setError(String(error)))}>
            {t('quickEntryAccessibility')}
          </button>
        </div>
      )}
      {error && <p className="runtime-warning is-error" role="alert">{error}</p>}
      {saved && <QuickEntryNotice t={t} entry={saved} onChange={setSaved} onMoved={refresh} />}
      {entries && !matches.length && (
        <div className="empty-state premium-empty">
          <TextCursorInput size={24} />
          <strong>{t(term ? 'noMatches' : 'quickEntryNoSnippets')}</strong>
          {!term && <button className="primary-button" onClick={create}><Plus size={16} /> {t('quickEntryCreate')}</button>}
        </div>
      )}
      {panel.length > 0 && (
        <section className="history-group">
          <h2>{t('quickEntryPanel')} {Math.min(entries.length, PANEL_LIMIT)}/{PANEL_LIMIT}</h2>
          {panel.map(row)}
        </section>
      )}
      {more.length > 0 && (
        <section className="history-group">
          <h2>{t('quickEntryMore')} {entries.length - PANEL_LIMIT}</h2>
          {more.map(row)}
        </section>
      )}
      {draft && (
        <QuickEntryEditor t={t} draft={draft} onCancel={() => setDraft(null)}
          onSaved={(entry) => {
            if (!draft.id) {
              setQuery('');
              setSaved(entry);
            }
            setDraft(null);
            refresh();
          }} />
      )}
      <SettingsSoftDialog dialog={deleteDialog} t={t} onClose={() => setDeleteTarget(null)} />
    </section>
  );
}
