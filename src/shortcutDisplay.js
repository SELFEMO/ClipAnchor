function detectPlatform() {
  const platformSource = typeof navigator === 'undefined' ? {} : navigator;
  const platform = String(platformSource.platform || '').toLowerCase();
  const userAgent = String(platformSource.userAgent || '').toLowerCase();
  if (platform.includes('mac') || userAgent.includes('mac os x')) return 'macos';
  if (platform.includes('win') || userAgent.includes('windows')) return 'windows';
  return 'linux';
}

const MODIFIERS = ['Ctrl', 'Meta', 'Alt', 'Shift'];

// 将浏览器 KeyboardEvent.key/code 与平台别名归一化为跨平台存储键名，避免同一快捷键出现多种拼写。
// Normalize browser KeyboardEvent.key/code values and platform aliases into cross-platform storage tokens to avoid duplicate spellings.
function normalizeKeyName(key, platform) {
  if (key === ' ') return 'Space';
  const raw = String(key || '').trim();
  const lower = raw.toLowerCase();
  if (!raw) return '';
  if (lower === 'control' || lower === 'ctrl') return 'Ctrl';
  if (lower === 'shift') return 'Shift';
  if (lower === 'alt' || lower === 'option') return 'Alt';
  if (['meta', 'command', 'cmd', 'super', 'win', 'windows'].includes(lower)) return 'Meta';
  if (['commandorcontrol', 'commandorctrl', 'cmdorctrl', 'cmdorcontrol'].includes(lower)) {
    return platform === 'macos' ? 'Meta' : 'Ctrl';
  }
  if (lower === 'esc' || lower === 'escape') return 'Esc';
  if (lower === 'up' || lower === 'arrowup') return 'Up';
  if (lower === 'down' || lower === 'arrowdown') return 'Down';
  if (lower === 'left' || lower === 'arrowleft') return 'Left';
  if (lower === 'right' || lower === 'arrowright') return 'Right';
  if (lower === 'enter' || lower === 'return') return 'Enter';
  if (lower === 'delete' || lower === 'del') return 'Delete';
  if (lower === 'insert' || lower === 'ins') return 'Insert';
  if (['+', '=', 'plus', 'equal'].includes(lower)) return 'Plus';
  if (lower === 'space') return 'Space';
  if (raw.length === 1) return raw.toUpperCase();
  return raw.charAt(0).toUpperCase() + raw.slice(1);
}

export function normalizeShortcutForStorage(value, platform = detectPlatform()) {
  const tokens = String(value || '')
    .replace(/(^|\+)\+\s*$/, '$1Plus')
    .split('+')
    .map((token) => normalizeKeyName(token, platform))
    .filter(Boolean);
  const modifiers = MODIFIERS.filter((modifier) => tokens.includes(modifier));
  return [...modifiers, ...tokens.filter((token) => !MODIFIERS.includes(token))].join('+');
}

export function captureShortcutValue(event) {
  // 修饰键只是录入过程，不能把未完成的组合提交给系统；重复按键也不应重复注册。
  // Modifier presses are intermediate input, not complete system shortcuts; repeats must not register again.
  if (event.repeat || event.isComposing) return '';
  let raw = event.key;
  if (event.altKey || event.shiftKey) {
    if (/^(Key[A-Z]|Digit[0-9])$/.test(event.code)) raw = event.code.slice(-1);
    if (event.code === 'Equal') raw = 'Plus';
  }
  const key = normalizeKeyName(raw);
  if (!key || MODIFIERS.includes(key) || key === 'Dead' || key === 'Unidentified') return '';
  const parts = [];
  if (event.ctrlKey) parts.push('Ctrl');
  if (event.metaKey) parts.push('Meta');
  if (event.altKey) parts.push('Alt');
  if (event.shiftKey) parts.push('Shift');
  parts.push(key);
  // 快捷键持久化使用跨平台规范名，是为了让同一份 settings.json 可以在 Windows、macOS 与 Linux 间迁移。
  // Shortcut persistence uses platform-neutral names so the same settings.json can move between Windows, macOS, and Linux.
  return parts.join('+');
}

function displayToken(token, platform = detectPlatform()) {
  const canonical = normalizeKeyName(token);
  if (platform === 'macos') {
    if (canonical === 'Ctrl') return 'Control';
    if (canonical === 'Alt') return 'Option';
    if (canonical === 'Meta') return 'Command';
    return canonical;
  }
  if (platform === 'windows') {
    if (canonical === 'Meta') return 'Win';
    return canonical;
  }
  if (canonical === 'Meta') return 'Super';
  return canonical;
}

export function shortcutDisplayTokens(value, platform = detectPlatform()) {
  return normalizeShortcutForStorage(value, platform)
    .split('+')
    .filter(Boolean)
    .map((token) => displayToken(token, platform));
}

export function formatShortcutForDisplay(value, platform = detectPlatform()) {
  // 显示层按运行平台翻译键名，是为了让 macOS 用户看到 Control/Option/Command，而 Windows/Linux 保持各自熟悉的命名。
  // The display layer translates key names per platform so macOS users see Control/Option/Command while Windows/Linux keep familiar labels.
  return shortcutDisplayTokens(value, platform).join('+');
}
