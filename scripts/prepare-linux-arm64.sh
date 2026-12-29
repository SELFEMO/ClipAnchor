#!/usr/bin/env bash
# 在 Ubuntu amd64 上构建隔离的 APT 缓存、ARM64 sysroot 与交叉编译工具链，避免污染宿主系统包。
# Provision an isolated APT cache, ARM64 sysroot, and cross-toolchain on Ubuntu amd64 without mutating host packages.
set -euo pipefail
shopt -s nullglob
export LC_ALL=C

cd "$(dirname "$0")/.."
. /etc/os-release
if [[ $ID != ubuntu || $(dpkg --print-architecture) != amd64 ]]; then
  echo "Preparing the Linux ARM64 cross toolchain requires Ubuntu amd64." >&2
  exit 1
fi

if [[ $PWD == *[$'\"\'\\\r\n']* ]]; then
  echo "Invalid checkout path for apt.conf." >&2
  exit 1
fi
mirror=${CLIPANCHOR_UBUNTU_PORTS_MIRROR:-https://mirrors.tuna.tsinghua.edu.cn/ubuntu-ports/}
if [[ ! $mirror =~ ^https://[^[:space:]#]+$ ]]; then
  echo "Expected an HTTPS Ubuntu ports mirror URL without whitespace or fragments." >&2
  exit 1
fi
root="$PWD/.cache/linux-arm64"
apt="$root/apt"
mkdir -p "$apt"/{empty,lists/partial}
touch "$apt/status"
for suite in "$VERSION_CODENAME" "$VERSION_CODENAME-updates" "$VERSION_CODENAME-security"; do
  printf 'deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] %s %s main\n' "$mirror" "$suite"
done > "$apt/arm64.list"
cat > "$apt/apt.conf" <<EOF
Dir::Etc::parts "$apt/empty";
Dir::Etc::main "/dev/null";
Dir::Etc::sourcelist "$apt/arm64.list";
Dir::Etc::sourceparts "$apt/empty";
Dir::State "$apt/";
Dir::State::status "$apt/status";
Dir::Cache "$apt/";
Dir::Log "$apt/";
APT::Architecture "arm64";
APT::Architectures { "arm64"; };
Acquire::Languages "none";
Acquire::AllowInsecureRepositories "false";
EOF

echo "[aarch64-unknown-linux-gnu] Downloading target development libraries"
APT_CONFIG="$apt/apt.conf" apt-get update --error-on=any
stage=$(mktemp -d "$root/prepare.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$stage/archives/partial"
APT_CONFIG="$apt/apt.conf" apt-get -o Dir::Cache::archives="$stage/archives/" --download-only --no-install-recommends -y install \
  libc6-dev libgtk-3-dev libwebkit2gtk-4.1-dev libdbus-1-dev libayatana-appindicator3-dev librsvg2-dev

echo "[aarch64-unknown-linux-gnu] Downloading host cross tools"
gcc_major=$(apt-cache depends gcc-aarch64-linux-gnu | sed -nE 's/^ +Depends: gcc-([0-9]+)-aarch64-linux-gnu$/\1/p')
if [[ ! $gcc_major =~ ^[0-9]+$ ]]; then
  echo "Cannot resolve gcc-aarch64-linux-gnu in the host Ubuntu package index." >&2
  exit 1
fi
(
  cd "$stage"
  apt-get download gcc-aarch64-linux-gnu "gcc-$gcc_major-aarch64-linux-gnu" "cpp-$gcc_major-aarch64-linux-gnu" \
    binutils-aarch64-linux-gnu "libgcc-$gcc_major-dev-arm64-cross"
)
echo "[aarch64-unknown-linux-gnu] Extracting cross tools and sysroot"
for package in "$stage"/*.deb; do
  dpkg-deb -x "$package" "$stage/toolchain"
done
for package in "$stage"/archives/*.deb; do
  dpkg-deb -x "$package" "$stage/sysroot"
done
if [[ ! -e "$stage/sysroot/lib" ]]; then ln -s usr/lib "$stage/sysroot/lib"; fi
for dir in toolchain sysroot; do
  if [[ -d "$root/$dir" ]]; then mv "$root/$dir" "$stage/previous-$dir"; fi
  mv "$stage/$dir" "$root/$dir"
done
echo "[aarch64-unknown-linux-gnu] Prepared $root"
