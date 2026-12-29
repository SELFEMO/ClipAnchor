#!/usr/bin/env sh
set -eu
# 使用同一载荷检查器，避免把安装器误当成便携程序并隐藏复制错误。
# Share payload validation rather than mistaking installers for portable executables and hiding copy errors.
exec node "$(dirname "$0")/package-portable.mjs" "$@"
