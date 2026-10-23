// 后端序号跨窗口共享，拒绝旧响应可以避免慢请求覆盖快捷键或另一个窗口的新设置。
// Backend epochs are shared across windows, so rejecting older responses preserves newer shortcut and window changes.
export function acceptSettings(current, incoming) {
  if (!incoming || typeof incoming !== 'object') return current;
  if (Number(incoming.settings_epoch || 0) < Number(current?.settings_epoch || 0)) return current;
  return incoming;
}

// 同一界面的写操作串行提交，既保留用户操作顺序，也让一次失败不阻塞后续独立修改。
// Serializing writes preserves user intent order while a failed operation cannot block later independent changes.
export function createMutationQueue() {
  let tail = Promise.resolve();
  return (operation) => {
    const result = tail.then(operation);
    tail = result.catch(() => {});
    return result;
  };
}

// 初始化、目录事件和手动刷新共用最新请求，慢扫描必须返回新扫描的结果，不能恢复旧词典。
// Initialization, directory events, and manual refresh share the latest request so slow scans return the newest result instead of restoring an old dictionary.
export function createLatestLoader(loader) {
  let sequence = 0;
  let latest = Promise.resolve();
  return (...args) => {
    const request = ++sequence;
    const pending = Promise.resolve().then(() => loader(...args)).then(
      (value) => request === sequence ? value : latest,
      (error) => {
        if (request !== sequence) return latest;
        throw error;
      }
    );
    latest = pending;
    return pending;
  };
}
