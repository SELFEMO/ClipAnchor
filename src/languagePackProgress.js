export const LANGUAGE_PACK_PROGRESS_INTERVAL_MS = 200;

// 仅在首条、末条或达到节流间隔时刷新进度，避免每翻译一条文案都重绘设置页。
// Flush on the first item, the last item, or when the throttle interval has elapsed so the settings page is not redrawn for every translated string.
export function shouldFlushLanguageProgress(nowMs, lastFlushMs, current, total, minIntervalMs = LANGUAGE_PACK_PROGRESS_INTERVAL_MS) {
  if (!total || current <= 0) return false;
  if (current === 1 || current >= total) return true;
  return nowMs - lastFlushMs >= minIntervalMs;
}

// 通过两帧 requestAnimationFrame（配合后台兜底定时器）确保浏览器先完成布局与绘制，再继续下一批语言包翻译。
// Yield across two requestAnimationFrame ticks (with a background timer fallback) so layout and paint finish before continuing language-pack translation.
export function yieldLanguagePackFrame() {
  if (typeof requestAnimationFrame !== 'function') {
    return new Promise((resolve) => setTimeout(resolve, 0));
  }
  const doubleRaf = new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(resolve));
  });
  return Promise.race([doubleRaf, new Promise((resolve) => setTimeout(resolve, 50))]);
}
