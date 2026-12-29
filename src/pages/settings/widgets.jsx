import { useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, CheckCircle2, ChevronDown, HelpCircle, Info, Minus, Plus, RotateCcw, TriangleAlert } from 'lucide-react';
import { captureShortcutValue } from '../../shortcutDisplay.js';

export function Switch({ checked, onChange }) {
  return <button type="button" role="switch" aria-checked={Boolean(checked)} className={`switch ${checked ? 'on' : ''}`} onClick={() => onChange(!checked)}><span /></button>;
}

export function captureShortcut(event, setter) {
  if (event.key === 'Tab') return;
  event.preventDefault();
  if (event.key === 'Escape' && !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey) {
    event.currentTarget.blur();
    return;
  }
  const shortcut = captureShortcutValue(event);
  if (shortcut) setter(shortcut);
}

export function selectPortablePath(event) {
  // 只读路径框获焦/双击时自动全选，保留各平台原生 Cmd/Ctrl+C 复制体验。
  // Selects the read-only path on focus or double-click so native Cmd/Ctrl+C copying works across macOS, Windows, and Linux.
  event.currentTarget.select();
}

export function Segmented({ value, options, onChange, className = '' }) {
  const classes = ['segmented', className].filter(Boolean).join(' ');
  return (
    <div className={classes}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          className={value === option.value ? 'active' : ''}
          title={option.label}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function DropdownSelect({ value, options, onChange, disabled = false, ariaLabel = '' }) {
  const trigger = useRef(null);
  const menu = useRef(null);
  const [highlight, setHighlight] = useState(null);
  const open = highlight !== null && !disabled;
  const selected = Math.max(0, options.findIndex((option) => option.value === value));

  // 根据滚动容器上下剩余空间动态决定下拉菜单展开方向与最大可见项数，并在滚动或缩放时关闭菜单。
  // Computes dropdown flip direction and visible row count from scroll-pane bounds, closing the menu on scroll or resize.
  useLayoutEffect(() => {
    if (!open) return;
    const button = trigger.current;
    const pane = button.closest('.settings-scroll') ?? document.documentElement;
    const bounds = pane.getBoundingClientRect();
    const rect = button.getBoundingClientRect();
    const above = rect.top - Math.max(0, bounds.top) - 8 - 6;
    const below = Math.min(window.innerHeight, bounds.bottom) - rect.bottom - 8 - 6;
    const list = menu.current;
    const row = Math.max(...Array.from(list.children, (item) => item.getBoundingClientRect().height));
    list.style.setProperty('--option-height', `${row}px`);
    const height = (count) => count * row + (count - 1) * 2 + 12;
    let count = Math.min(6, options.length);
    const up = below < height(count) && above > below;
    const space = up ? above : below;
    while (count > 1 && height(count) > space) count--;
    list.classList.toggle('above', up);
    list.style.maxHeight = `${Math.min(space, height(count))}px`;
    list.style.left = `${Math.max(Math.max(0, bounds.left) + 8 - rect.left,
      Math.min(0, Math.min(window.innerWidth, bounds.right) - 8 - rect.right))}px`;
    const close = () => setHighlight(null);
    pane.addEventListener('scroll', close);
    window.addEventListener('resize', close);
    return () => {
      pane.removeEventListener('scroll', close);
      window.removeEventListener('resize', close);
    };
  }, [open, options.length]);

  useLayoutEffect(() => {
    if (!open) return;
    const item = menu.current.children[highlight];
    item.focus({ preventScroll: true });
    item.scrollIntoView({ block: 'nearest' });
  }, [open, highlight]);

  function choose(optionValue) {
    setHighlight(null);
    trigger.current.focus({ preventScroll: true });
    if (optionValue !== value) onChange(optionValue);
  }

  function handleKey(event) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const next = highlight + (event.key === 'ArrowDown' ? 1 : -1);
      setHighlight(open ? Math.max(0, Math.min(options.length - 1, next)) : selected);
    } else if (open && event.key === 'Escape') {
      event.preventDefault();
      choose(value);
    } else if (open && event.key === 'Enter') {
      event.preventDefault();
      choose(options[highlight].value);
    }
  }

  return (
    <div
      className={`codex-dropdown ${open ? 'open' : ''}`}
      onKeyDown={handleKey}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setHighlight(null);
      }}
    >
      <button
        ref={trigger}
        type="button"
        className="codex-dropdown-button"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={ariaLabel}
        disabled={disabled}
        onMouseDown={(event) => { if (open) event.preventDefault(); }}
        onClick={() => setHighlight(open ? null : selected)}
      >
        <span title={options[selected]?.label}>{options[selected]?.label || value}</span>
        <ChevronDown size={16} aria-hidden="true" />
      </button>
      {open ? (
        <div className="codex-dropdown-menu" role="listbox" aria-label={ariaLabel} ref={menu}>
          {options.map((option) => (
            <button
              key={option.value}
              tabIndex={-1}
              type="button"
              role="option"
              aria-selected={option.value === value}
              className={option.value === value ? 'selected' : ''}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => choose(option.value)}
            >
              <span>{option.label}</span>
              {option.value === value ? <Check size={16} aria-hidden="true" /> : null}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function estimateHelpBubbleWidth(text) {
  const content = Array.from(String(text || '').trim());
  const weightedLength = content.reduce((sum, char) => {
    if (/\s/.test(char)) return sum + 0.32;
    if (/[\u2e80-\u9fff\uff00-\uffef]/.test(char)) return sum + 1.05;
    if (/[A-Z0-9]/.test(char)) return sum + 0.72;
    return sum + 0.56;
  }, 0);
  const hasCjk = content.some((char) => /[\u2e80-\u9fff\uff00-\uffef]/.test(char));
  const targetLineUnits = hasCjk ? 18 : 34;
  const estimatedLines = Math.max(1, Math.ceil(weightedLength / targetLineUnits));
  const balancedUnits = Math.ceil(weightedLength / Math.min(3, estimatedLines));
  const preferred = Math.round(42 + balancedUnits * (hasCjk ? 13.5 : 8.2));
  const viewportMax = Math.max(180, window.innerWidth - 36);
  // 气泡按“预计行数 + 文本长度”估算宽度，而不是固定宽度，避免短文案过宽、长文案最后一行只剩一两个字。
  // Bubble width is estimated from expected line count plus text length instead of a fixed value, avoiding oversized short hints and one-word trailing lines.
  return Math.min(Math.max(168, preferred), Math.min(360, viewportMax));
}

// 按触发点在视口中的水平位置计算气泡左偏移与箭头锚点，避免气泡贴边溢出。
// Computes bubble left offset and arrow anchor from trigger position within the viewport to prevent horizontal clipping.
function calculateHelpBubblePlacement(rect, width) {
  const margin = 18;
  const center = rect.left + rect.width / 2;
  const viewportWidth = window.innerWidth;
  const normalized = Math.max(-1, Math.min(1, (center - viewportWidth / 2) / Math.max(1, viewportWidth / 2)));
  const anchorRatio = Math.max(0.42, Math.min(0.58, 0.5 + normalized * 0.13));
  const unclampedLeft = center - width * anchorRatio;
  const left = Math.min(Math.max(margin, unclampedLeft), viewportWidth - width - margin);
  const actualAnchor = Math.max(20, Math.min(width - 20, center - left));
  const align = actualAnchor < width * 0.45 ? 'left' : actualAnchor > width * 0.55 ? 'right' : 'center';
  return { left, actualAnchor, align };
}

export function HelpTip({ text }) {
  const tipRef = useRef(null);
  const bubbleRef = useRef(null);
  const [bubble, setBubble] = useState(null);
  const open = Boolean(bubble);

  useLayoutEffect(() => {
    if (!bubbleRef.current) return;
    const tip = tipRef.current;
    const rect = tip.getBoundingClientRect();
    const height = bubbleRef.current.offsetHeight;
    const gap = 10;
    const margin = 18;
    const above = rect.top - gap - margin;
    const below = window.innerHeight - rect.bottom - gap - margin;
    const useTop = height <= above || (height > below && above >= below);
    const top = useTop ? Math.max(rect.top - gap, margin + height)
      : Math.min(rect.bottom + gap, window.innerHeight - margin - height);
    setBubble(current => current && ({ ...current, top, placement: useTop ? 'top' : 'bottom' }));

    const pane = tip.closest('.settings-scroll') ?? document.documentElement;
    const closeOnEscape = (event) => {
      if (event.key === 'Escape') hideBubble();
    };
    pane.addEventListener('scroll', hideBubble);
    window.addEventListener('keydown', closeOnEscape);
    return () => {
      pane.removeEventListener('scroll', hideBubble);
      window.removeEventListener('keydown', closeOnEscape);
    };
  }, [open, text]);

  if (!text) return null;

  function showBubble() {
    if (open) return;
    const rect = tipRef.current?.getBoundingClientRect();
    if (!rect) return;
    const width = estimateHelpBubbleWidth(text);
    const { left, actualAnchor, align } = calculateHelpBubblePlacement(rect, width);
    setBubble({ left, width, anchorX: actualAnchor, align });
  }

  function hideBubble() {
    setBubble(null);
  }

  return (
    <>
      <span
        ref={tipRef}
        className="help-tip"
        tabIndex="0"
        aria-label={text}
        onMouseEnter={showBubble}
        onMouseLeave={hideBubble}
        onFocus={showBubble}
        onBlur={hideBubble}
      >
        <HelpCircle size={14} />
      </span>
      {bubble ? createPortal(
        <span
          ref={bubbleRef}
          className={`help-bubble floating-help-bubble ${bubble.placement === 'bottom' ? 'below' : 'above'} align-${bubble.align}`}
          style={{ left: bubble.left, top: bubble.top, width: bubble.width, '--help-anchor-x': `${bubble.anchorX}px` }}
        >
          {text}
        </span>,
        document.body
      ) : null}
    </>
  );
}

export function SettingName({ children, help }) {
  return <span className="setting-name"><span>{children}</span><HelpTip text={help} /></span>;
}

export function Stepper({ value, min, max, step = 5, suffix = '', onChange, onReset, resetLabel = 'Reset' }) {
  const current = Number(value);
  const clamp = (next) => Math.min(max, Math.max(min, next));
  const update = (next) => onChange(clamp(next));
  return (
    <div className="stepper-control">
      <button type="button" aria-label="Decrease" disabled={current <= min} onClick={() => update(current - step)}><Minus size={14} /></button>
      <strong>{current}{suffix}</strong>
      <button type="button" aria-label="Increase" disabled={current >= max} onClick={() => update(current + step)}><Plus size={14} /></button>
      {onReset ? <button type="button" className="reset-stepper" aria-label={resetLabel} title={resetLabel} onClick={() => onReset()}><RotateCcw size={13} /></button> : null}
    </div>
  );
}

export function SettingsSoftDialog({ dialog, t, onClose }) {
  if (!dialog) return null;
  const DialogIcon = { success: CheckCircle2, info: Info, warning: TriangleAlert, error: TriangleAlert }[dialog.icon] || HelpCircle;
  async function runConfirm() {
    const action = dialog.onConfirm;
    onClose();
    if (action) {
      try { await action(); } catch (error) { window.dispatchEvent(new CustomEvent('clipanchor-action-error', { detail: String(error) })); }
    }
  }
  async function runCancel() {
    const action = dialog.onCancel;
    onClose();
    if (action) {
      try { await action(); } catch (error) { window.dispatchEvent(new CustomEvent('clipanchor-action-error', { detail: String(error) })); }
    }
  }
  return (
    <div className="soft-modal-backdrop settings-dialog-backdrop" role="presentation" onClick={onClose}>
      <section className={`soft-modal-card settings-dialog-card ${dialog.danger ? 'danger' : ''} ${dialog.wide ? 'wide' : ''}`} role="dialog" aria-modal="true" onClick={(event) => event.stopPropagation()}>
        <span className={`settings-dialog-icon ${dialog.icon || ''}`}><DialogIcon size={19} /></span>
        <div className="settings-dialog-copy">
          <strong>{dialog.title}</strong>
          <p>{dialog.message}</p>
        </div>
        <div className="settings-dialog-actions">
          {dialog.kind === 'confirm' ? <button className="soft-button" onClick={runCancel}>{dialog.cancelLabel || t('cancel')}</button> : null}
          <button className={dialog.danger ? 'soft-button danger-line' : 'primary-button'} onClick={dialog.kind === 'confirm' ? runConfirm : onClose}>{dialog.confirmLabel || t('ok')}</button>
        </div>
      </section>
    </div>
  );
}
