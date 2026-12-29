$ErrorActionPreference = "Stop"
# 使用同一载荷检查器，缺失可执行文件时必须失败而不是生成只有安装包的空壳目录。
# Share payload validation so a missing executable fails instead of producing an installer-only shell directory.
node "$PSScriptRoot\package-portable.mjs" @args
exit $LASTEXITCODE
