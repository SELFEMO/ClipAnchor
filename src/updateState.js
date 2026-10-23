// 完整性校验失败仍可提供浏览器下载，但安装按钮只能对应后端确认可安装的包。
// Integrity failures may still offer a browser download, while installation requires a package the backend has marked ready.
export function updateAction(status) {
  if (['checking', 'downloading', 'installing', 'no_update'].includes(status?.status)) return null;
  if (status?.install_ready) return 'install';
  return status?.asset_url ? 'download' : null;
}
