import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { listen } from '@tauri-apps/api/event';
import { ArrowUp, Copy, FileIcon, FolderOpen, ImageIcon, Layers, Pencil, Pin, Plus, RefreshCw, Save, Search, ShieldCheck, Sparkles, Star, Trash, X } from 'lucide-react';
import { api } from '../api.js';
import { safeImageSrc } from '../safeImageSrc.js';
import { useTransientScrollbar } from '../useTransientScrollbar.js';
import { QuickEntryEditor, QuickEntryNotice } from './QuickEntryPage.jsx';

function iconFor(kind) {
  if (kind === 'image') return <ImageIcon size={18} />;
  if (kind === 'file') return <FileIcon size={18} />;
  return <Layers size={18} />;
}

// 按记录 ID 异步加载缩略图 Data URL，并通过 active 标志忽略组件卸载或记录切换后的过期响应。
// Load thumbnail data URLs asynchronously by record ID and use an active flag to ignore stale responses after unmount or record switch.
function ImageThumb({ record, t }) {
  const [src, setSrc] = useState('');
  useEffect(() => {
    let active = true;
    setSrc('');
    if (!record.image_path) return undefined;
    api.readImageDataUrl(record.id).then((value) => {
      if (active) setSrc(safeImageSrc(value));
    }).catch(() => {
      if (active) setSrc('');
    });
    return () => { active = false; };
  }, [record.id, record.image_path]);

  if (src) return <img className="thumb" src={src} alt={t('image')} />;
  return <div className="thumb placeholder">{iconFor(record.kind)}</div>;
}

function FileThumb({ record }) {
  const count = record.file_paths?.length || 0;
  const hasImages = record.file_paths?.some((path) => /\.(png|jpe?g|webp|bmp|gif|tiff?)$/i.test(path));
  return (
    <div className={`thumb file-thumb file-kind-thumb ${hasImages ? 'image-file' : ''}`} title={recordDetail(record)}>
      {hasImages ? <ImageIcon size={18} /> : <FolderOpen size={18} />}
      {count > 1 ? <small>{count}</small> : null}
    </div>
  );
}

function PreviewThumb({ record, t }) {
  if (record.kind === 'image' || record.image_path) return <ImageThumb record={record} t={t} />;
  if (record.kind === 'file') return <FileThumb record={record} />;
  return <div className="thumb placeholder">{iconFor(record.kind)}</div>;
}

function recordDetail(record) {
  if (record.kind === 'file' && record.file_paths?.length) {
    return record.file_paths.map((path) => path.split(/[\\/]/).pop()).filter(Boolean).slice(0, 3).join(' · ');
  }
  return record.text_content || record.summary;
}

function recordTitle(record) {
  if (record.kind === 'file' && record.file_paths?.length === 1) {
    return record.file_paths[0].split(/[\\/]/).pop() || record.summary;
  }
  return record.summary;
}

function humanBytes(bytes) {
  const units = ['B', 'KB', 'MB', 'GB'];
  let value = Number(bytes || 0);
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value.toFixed(index === 0 ? 0 : 1)} ${units[index]}`;
}

function ConfirmDialog({ config, onClose, onError }) {
  if (!config) return null;
  return (
    <div className="modal-backdrop native-confirm-backdrop" role="presentation" onMouseDown={onClose}>
      <section className="native-confirm-modal" role="dialog" aria-modal="true" onMouseDown={(event) => event.stopPropagation()}>
        <div className={config.success ? 'native-confirm-icon is-success' : 'native-confirm-icon'}>{config.danger ? <Trash size={18} /> : <ShieldCheck size={18} />}</div>
        <div className="native-confirm-copy">
          <strong>{config.title}</strong>
          <p>{config.message}</p>
        </div>
        <div className="native-confirm-actions">
          <button className="soft-button" onClick={onClose}>{config.cancelLabel}</button>
          <button className={config.danger ? 'danger-button' : 'primary-button'} onClick={() => {
            onClose();
            Promise.resolve().then(config.onConfirm).catch((error) => onError(String(error)));
          }}>
            {config.confirmLabel}
          </button>
        </div>
      </section>
    </div>
  );
}

function TextRecordDialog({ mode, value, error, t, onChange, onCancel, onSave }) {
  if (!mode) return null;
  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={onCancel}>
      <section className="text-record-modal" role="dialog" aria-modal="true" onMouseDown={(event) => event.stopPropagation()}>
        <div className="modal-head">
          <div>
            <p className="eyebrow">{mode === 'create' ? t('manualTextEyebrow') : t('editTextEyebrow')}</p>
            <h2>{mode === 'create' ? t('addTextRecord') : t('editTextRecord')}</h2>
          </div>
          <button className="icon-action" onClick={onCancel} title={t('cancel')}>
            <X size={16} />
          </button>
        </div>
        <div className="text-record-body">
          <textarea
            autoFocus
            className="text-record-editor"
            value={value}
            onChange={(event) => onChange(event.target.value)}
            placeholder={t('textRecordPlaceholder')}
          />
          {error ? <p className={error.isError ? 'runtime-warning is-error' : 'runtime-warning'} role="alert">{error.message}</p> : null}
        </div>
        <div className="modal-actions">
          <button className="soft-button" onClick={onCancel}>{t('cancel')}</button>
          <button className="primary-button" onClick={onSave}>
            <Save size={16} /> {t('save')}
          </button>
        </div>
      </section>
    </div>
  );
}

export default function ClipboardPage({ t, refreshKey, mode, titlebarContent, quickEntrySupported, updateDialogOpen, hideAfterCopy, onEditingChange }) {
  const favoriteMode = mode === 'favorites';
  const paneRef = useRef(null);
  const bindPane = useTransientScrollbar(paneRef);
  const [query, setQuery] = useState('');
  const searchRef = useRef(null);
  const [activeId, setActiveId] = useState(null);
  const activeRowRef = useRef(null);
  const requestRef = useRef(0);
  const [actionError, setActionError] = useState('');
  const [kind, setKind] = useState('all');
  const [visibleRecords, setRecords] = useState([]);
  const [selected, setSelected] = useState(new Set());
  const [dialogMode, setDialogMode] = useState(null);
  const [savedEntry, setSavedEntry] = useState(null);
  const [editingId, setEditingId] = useState('');
  const [draftText, setDraftText] = useState('');
  const [textError, setTextError] = useState(null);
  const [showBackTop, setShowBackTop] = useState(false);
  const [confirmConfig, setConfirmConfig] = useState(null);
  const [copiedId, setCopiedId] = useState(null);
  const copyTimerRef = useRef(null);

  useEffect(() => () => window.clearTimeout(copyTimerRef.current), []);

  useEffect(() => {
    if (!dialogMode) return;
    onEditingChange(true);
    return () => onEditingChange(false);
  }, [dialogMode, onEditingChange]);

  useEffect(() => {
    activeRowRef.current?.scrollIntoView({ block: 'nearest' });
  }, [activeId]);

  useEffect(() => {
    if (dialogMode || confirmConfig || updateDialogOpen) return;
    let disposed = false;
    const subscription = listen('clipanchor-main-window-activated', (event) => {
      if (disposed || !event.payload) return;
      searchRef.current?.focus();
      searchRef.current?.select();
    }).catch((error) => {
      if (!disposed) setActionError(String(error));
    });
    return () => {
      disposed = true;
      subscription.then((off) => off?.()).catch(console.error);
    };
  }, [dialogMode, confirmConfig, updateDialogOpen]);

  useEffect(() => {
    setKind('all');
    setSavedEntry(null);
    setSelected(new Set());
    setActiveId(null);
  }, [favoriteMode]);

  useEffect(() => {
    const pane = paneRef.current;
    if (!pane) return undefined;
    const updateBackTopVisibility = () => setShowBackTop(pane.scrollTop > 160);
    updateBackTopVisibility();
    // 返回顶部按钮只在内容真正滚动后出现，是为了避免工具栏占用横向空间并保持历史操作区稳定。
    // The back-to-top button appears only after real scrolling so the toolbar stays stable and does not waste horizontal space.
    pane.addEventListener('scroll', updateBackTopVisibility, { passive: true });
    return () => pane.removeEventListener('scroll', updateBackTopVisibility);
  }, [favoriteMode, refreshKey]);

  const refresh = () => {
    const requestKind = favoriteMode ? (kind === 'all' ? 'favorite' : `favorite:${kind}`) : kind;
    const sequence = ++requestRef.current;
    api.listHistory(query, requestKind).then((next) => {
      // 搜索响应可能乱序，只接受最新筛选条件的结果，避免用户对过期记录执行操作。
      // Search responses may arrive out of order; accept only the current filter before users act on records.
      if (sequence === requestRef.current) setRecords(next);
    }).catch((error) => { if (sequence === requestRef.current) setActionError(String(error)); });
  };

  useEffect(() => {
    refresh();
    return () => { requestRef.current += 1; };
  }, [query, kind, refreshKey, favoriteMode]);

  const stats = useMemo(() => {
    const pinned = visibleRecords.filter((record) => record.is_pinned).length;
    const bytes = visibleRecords.reduce((sum, record) => sum + Number(record.bytes || 0), 0);
    return { total: visibleRecords.length, pinned, bytes: humanBytes(bytes) };
  }, [visibleRecords]);

  const filtered = query || kind !== 'all';

  const groups = useMemo(() => {
    if (favoriteMode) {
      const title = kind === 'all' ? t('favorites') : t(kind);
      return [{ key: 'favorites', title, items: visibleRecords }].filter((group) => group.items.length);
    }
    const title = kind === 'all' ? t('recent') : t(kind);
    return [{ key: kind, title, items: visibleRecords }].filter((group) => group.items.length);
  }, [favoriteMode, kind, visibleRecords, t]);

  // 复制或置顶前先校验底层文件/记录是否仍然有效，失效时直接引导用户强制清理脏记录。
  // Validate the underlying file or record before copying or pinning, prompting the user to force-delete stale records when invalid.
  async function ensureRecordValid(record) {
    const valid = await api.validateRecord(record.id);
    if (!valid.valid) {
      setConfirmConfig({
        title: t('invalidTitle'),
        message: t('invalid'),
        confirmLabel: t('delete'),
        cancelLabel: t('cancel'),
        danger: true,
        onConfirm: async () => {
          await api.deleteRecordsForce([record.id]);
          refresh();
        },
      });
      return false;
    }
    return true;
  }

  async function handleCopy(record) {
    try {
      if (!(await ensureRecordValid(record))) return;
      await api.copyItem(record.id);
      if (hideAfterCopy) {
        await api.closeMainWindow('regular');
        return;
      }
      setCopiedId(record.id);
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => setCopiedId(null), 1500);
    } catch (error) { setActionError(String(error)); }
  }

  function handleSearchKey(event) {
    if (event.nativeEvent.isComposing || !visibleRecords.length) return;
    const index = visibleRecords.findIndex((record) => record.id === activeId);
    if (event.key === 'Enter' && index !== -1) {
      event.preventDefault();
      handleCopy(visibleRecords[index]);
      return;
    }
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    const last = visibleRecords.length - 1;
    const next = event.key === 'ArrowDown' ? Math.min(index + 1, last) : (index === -1 ? last : Math.max(0, index - 1));
    setActiveId(visibleRecords[next].id);
  }

  async function handlePinPopup(record) {
    try {
      if (!(await ensureRecordValid(record))) return;
      // 历史记录置顶复用后端临时弹窗缓存，是为了避免重新写剪贴板造成监听服务重复生成普通弹窗。
      // History-to-popup pinning reuses the backend temporary popup cache to avoid rewriting the clipboard and spawning a duplicate normal popup.
      await api.pinHistoryItem(record.id);
    } catch (error) { setActionError(String(error)); }
  }

  async function toggleFavorite(record) {
    try {
      // 收藏状态直接落库，是为了让导入导出、清空保护和列表置顶始终使用同一可信状态源。
      // Favorite state is persisted directly so import/export, clear protection, and list pinning all share one reliable source of truth.
      await api.toggleRecordPin(record.id, !record.is_pinned);
      refresh();
    } catch (error) { setActionError(String(error)); }
  }

  function startCreateText() {
    setEditingId('');
    setDraftText('');
    setDialogMode('create');
  }

  function startEditText(record) {
    setEditingId(record.id);
    setDraftText(record.text_content || record.summary || '');
    setDialogMode('edit');
  }

  function closeDialog() {
    setDialogMode(null);
    setEditingId('');
    setDraftText('');
    setTextError(null);
  }

  async function saveTextRecord() {
    if (!draftText.trim()) {
      setTextError({ message: t('textRecordEmpty'), isError: false });
      return;
    }
    try {
      if (dialogMode === 'create') {
        // 收藏夹页面新增文本默认加入收藏，是为了让用户在当前工作区创建的内容立即出现在该工作区。
        // Text created from the Favorites page is favorited by default so content created in the current workspace appears there immediately.
        await api.createTextRecord(draftText, favoriteMode);
      } else if (dialogMode === 'edit') {
        await api.updateTextRecord(editingId, draftText);
      }
      closeDialog();
      refresh();
    } catch (error) {
      setTextError({ message: String(error), isError: true });
    }
  }

  function removeRecord(record) {
    setConfirmConfig({
      title: record.is_pinned ? t('confirmDeleteFavoriteTitle') : t('confirmDeleteOneTitle'),
      message: record.is_pinned ? t('confirmDeleteFavorite') : t('confirmDeleteOne'),
      confirmLabel: t('delete'),
      cancelLabel: t('cancel'),
      danger: true,
      onConfirm: async () => {
        // 收藏记录的单条删除通过强制删除执行，是为了把“二次确认”作为唯一额外步骤，而不是要求用户先取消收藏。
        // Favorite single-item deletion uses force delete so the extra confirmation is the only additional step instead of forcing an unfavorite action first.
        const deleter = record.is_pinned ? api.deleteRecordsForce : api.deleteRecords;
        await deleter([record.id]);
        setSelected((current) => {
          const next = new Set(current);
          next.delete(record.id);
          return next;
        });
        refresh();
      },
    });
  }

  const targets = visibleRecords.filter((record) => selected.has(record.id));

  function removeSelected() {
    if (!targets.length) return;
    const favoriteCount = targets.filter((record) => record.is_pinned).length;
    const hasFavorites = favoriteCount > 0;
    setConfirmConfig({
      title: hasFavorites ? t('confirmDeleteSelectedFavoriteTitle') : t('confirmDeleteSelectedTitle'),
      message: t(hasFavorites ? 'confirmDeleteSelectedFavorite' : 'confirmDeleteSelected')
        .replace('{count}', String(targets.length))
        .replace('{favorites}', String(favoriteCount)),
      confirmLabel: t('delete'),
      cancelLabel: t('cancel'),
      danger: true,
      onConfirm: async () => {
        const ids = targets.map((record) => record.id);
        await (hasFavorites ? api.deleteRecordsForce(ids) : api.deleteRecords(ids));
        setSelected(new Set());
        refresh();
      },
    });
  }

  async function refreshFavoritesValidity() {
    try {
      const invalid = await api.validateFavorites();
      if (!invalid.length) {
        setConfirmConfig({
          title: t('favoritesValidTitle'),
          message: t('favoritesValid'),
          confirmLabel: t('ok'),
          cancelLabel: t('cancel'),
          success: true,
          onConfirm: () => {},
        });
        return;
      }
      const preview = invalid.slice(0, 4).map(recordTitle);
      const message = t('favoritesInvalid')
        .replace('{count}', String(invalid.length))
        .replace('{preview}', String(preview.length));
      setConfirmConfig({
        title: t('favoritesInvalidTitle'),
        message: `${message} ${preview.join(' / ')}`,
        confirmLabel: t('delete'),
        cancelLabel: t('cancel'),
        danger: true,
        onConfirm: async () => {
          await api.deleteRecordsForce(invalid.map((record) => record.id));
          refresh();
        },
      });
    } catch (error) { setActionError(String(error)); }
  }

  function scrollToTop() {
    // 历史记录可能非常长，提供显式回到顶部入口可以减少用户反复滚动查找的成本。
    // History can be very long, so an explicit back-to-top action reduces repeated manual scrolling.
    paneRef.current?.scrollTo({ top: 0, behavior: 'smooth' });
  }

  return (
    <section className="clipboard-pane scroll-area" ref={bindPane}>
      {titlebarContent && createPortal(
        <>
          <label className="history-search-field">
            <Search size={18} />
            <input
              ref={searchRef}
              value={query}
              onChange={(event) => { setQuery(event.target.value); setActiveId(null); }}
              onKeyDown={handleSearchKey}
              onBlur={() => setActiveId(null)}
              placeholder={t('search')}
            />
          </label>
          {showBackTop ? (
            <button className="floating-back-top" onClick={scrollToTop} title={t('backToTop')} aria-label={t('backToTop')}>
              <ArrowUp size={17} />
            </button>
          ) : null}
          <button className="soft-button add-text-button" onClick={startCreateText}>
            <Plus size={16} /> {t('addText')}
          </button>
        </>,
        titlebarContent
      )}
      {actionError ? <p className="runtime-warning is-error" role="alert">{actionError}</p> : null}
      {savedEntry && <QuickEntryNotice t={t} entry={savedEntry} onChange={setSavedEntry} />}
      <div className="clipboard-hero compact-history-hero">
        <div>
          <p className="eyebrow">{favoriteMode ? t('favoritesEyebrow') : t('historyEyebrow')}</p>
          <h1>{favoriteMode ? t('favoritesTitle') : t('clipboardTitle')}</h1>
        </div>
        <div className="metric-grid">
          <div className="metric-card">
            <strong>{stats.total}</strong>
            <span>{t('itemCount')}</span>
          </div>
          <div className="metric-card coral">
            <strong>{stats.pinned}</strong>
            <span>{t('protectedCount')}</span>
          </div>
          <div className="metric-card ghosted">
            <strong>{stats.bytes}</strong>
            <span>{t('totalBytes')}</span>
          </div>
        </div>
      </div>

      <div className="history-control-panel">
        <div className="history-action-bar">
          <div className="filter-chips" aria-label={t('filters')}>
            {['all', 'text', 'image', 'file'].map((name) => (
              <button key={name} className={kind === name ? 'active' : ''} onClick={() => setKind(name)}>{favoriteMode && name === 'all' ? t('allFavorites') : t(name)}</button>
            ))}
          </div>
          <div className="history-management-actions">
            {favoriteMode ? (
              <button className="soft-button" onClick={refreshFavoritesValidity}>
                <RefreshCw size={16} /> {t('refreshFavorites')}
              </button>
            ) : null}
            <button className="soft-button danger-line" disabled={!targets.length} onClick={removeSelected}>
              <Trash size={16} /> {t('delete')}{targets.length ? ` · ${targets.length}` : ''}
            </button>
          </div>
        </div>
      </div>

      <div className="history-list compact-history-list">
        {!visibleRecords.length && (
          <div className="empty-state premium-empty">
            <Sparkles size={28} />
            <strong>{filtered ? t('noMatches') : favoriteMode ? t('favoriteOnlyEmpty') : t('empty')}</strong>
          </div>
        )}
        {groups.map((group) => (
          <section className="history-group" key={group.key}>
            <h2>{group.key === 'favorites' ? <ShieldCheck size={15} /> : null}{group.title}</h2>
            {group.items.map((record) => (
                <article
                  className={`history-item compact-history-item ${record.is_pinned ? 'favorite' : ''} ${activeId === record.id ? 'keyboard-active' : ''}`}
                  key={record.id}
                  ref={activeId === record.id ? activeRowRef : null}
                  onDoubleClick={() => handleCopy(record)}
                >
                <label className="select-dot" onDoubleClick={(event) => event.stopPropagation()}>
                  <input
                    type="checkbox"
                    checked={selected.has(record.id)}
                    onChange={(event) => {
                      const next = new Set(selected);
                      event.target.checked ? next.add(record.id) : next.delete(record.id);
                      setSelected(next);
                    }}
                  />
                  <span />
                </label>
                {/* 收藏标记前置到标题区域，避免星号挤在标题末尾造成阅读断点。 */}
                {/* The favorite marker is placed before the title so it reads as item state instead of trailing text noise. */}
                <PreviewThumb record={record} t={t} />
                <div className="record-main">
                  {(() => {
                    const title = recordTitle(record);
                    const fullDetail = recordDetail(record);
                    const detail = (fullDetail.startsWith(title) ? fullDetail.slice(title.length) : fullDetail).trim();
                    return (
                      <>
                        <strong className="record-title-line" title={fullDetail || title}>
                          {record.is_pinned ? <Star className="favorite-title-marker" size={13} aria-hidden="true" /> : null}
                          <span>{title}</span>
                        </strong>
                        {detail && detail !== title.trim() ? <span title={fullDetail}>{detail}</span> : null}
                      </>
                    );
                  })()}
                  <small>{new Date(record.created_at).toLocaleString()} · {humanBytes(record.bytes)}</small>
                </div>
                <div className="record-actions" onDoubleClick={(event) => event.stopPropagation()}>
                  {favoriteMode && quickEntrySupported && record.kind === 'text' && (
                    <button className="quick-entry-link" onClick={() => {
                      setSavedEntry(null);
                      setDraftText(record.text_content || record.summary || '');
                      setDialogMode('snippet');
                    }}>{t('quickEntryFromFavorite')}</button>
                  )}
                  {record.kind === 'text' && (
                    <button className="icon-action" onClick={() => startEditText(record)} title={t('editText')}>
                      <Pencil size={16} />
                    </button>
                  )}
                  <button className={record.is_pinned ? 'icon-action active' : 'icon-action'} onClick={() => toggleFavorite(record)} title={record.is_pinned ? t('unmarkFavorite') : t('markFavorite')}>
                    <Star size={16} />
                  </button>
                  <button className="icon-action pin-action" onClick={() => handlePinPopup(record)} title={t('quickPin')}>
                    <Pin size={16} />
                  </button>
                  <button className="icon-action danger-icon" onClick={() => removeRecord(record)} title={t('deleteOne')}>
                    <Trash size={16} />
                  </button>
                  <button className="pill-action" onClick={() => handleCopy(record)}>
                    <Copy size={16} />
                    <span className="copy-label" aria-live="polite">
                      <span style={{ visibility: copiedId === record.id ? 'hidden' : 'visible' }}>{t('copy')}</span>
                      <span style={{ visibility: copiedId === record.id ? 'visible' : 'hidden' }}>{t('copied')}</span>
                    </span>
                  </button>
                </div>
              </article>
            ))}
          </section>
        ))}
      </div>

      <ConfirmDialog config={confirmConfig} onClose={() => setConfirmConfig(null)} onError={setActionError} />

      {dialogMode === 'snippet' ? (
        <QuickEntryEditor t={t} draft={{ text: draftText }} onCancel={closeDialog}
          onSaved={(entry) => { setSavedEntry(entry); closeDialog(); }} />
      ) : (
        <TextRecordDialog
          mode={dialogMode}
          value={draftText}
          error={textError}
          t={t}
          onChange={(value) => { setDraftText(value); setTextError(null); }}
          onCancel={closeDialog}
          onSave={saveTextRecord}
        />
      )}
    </section>
  );
}
