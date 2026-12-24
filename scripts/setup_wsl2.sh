#!/usr/bin/env bash
set -euo pipefail

# ReactorGrid: 1-command WSL2 / Ubuntu 24.04 bootstrap.
# Installs system compilers, protobuf-compiler, Rust toolchain, Node (if absent),
# and delegates cgroups v2 for non-root execution.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "=== ReactorGrid WSL2 / Linux Bootstrap ==="
uname -a
echo "cgroup fs type: $(stat -fc %T /sys/fs/cgroup 2>/dev/null || echo 'missing')"
echo "cgroup controllers: $(cat /sys/fs/cgroup/cgroup.controllers 2>/dev/null || echo 'missing')"

sudo apt-get update -y
sudo apt-get install -y --no-install-recommends \
  build-essential \
  g++ \
  python3 \
  protobuf-compiler \
  pkg-config \
  libssl-dev \
  curl \
  ca-certificates \
  git

if ! command -v rustc >/dev/null 2>&1; then
  echo "[reactorgrid] Installing Rust via rustup..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
  # shellcheck source=/dev/null
  source "${HOME}/.cargo/env"
fi

echo "[reactorgrid] Tool versions:"
rustc --version
cargo --version
protoc --version
g++ --version | head -n 1
python3 --version

if ! command -v node >/dev/null 2>&1; then
  echo "[reactorgrid] Installing Node.js 22 LTS..."
  curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
  sudo apt-get install -y nodejs
fi
node --version
npm --version

echo "[reactorgrid] Delegating cgroups v2 subtree..."
chmod +x "${SCRIPT_DIR}/delegate_cgroup.sh"
if ! "${SCRIPT_DIR}/delegate_cgroup.sh" "$(id -un)"; then
  echo "[reactorgrid] WARNING: cgroups v2 delegation did not succeed yet." >&2
  echo "  If on WSL2, ensure %USERPROFILE%\\.wslconfig has:" >&2
  echo "    [wsl2]" >&2
  echo "    kernelCommandLine = cgroup_no_v1=all systemd.unified_cgroup_hierarchy=1" >&2
  echo "  Then run 'wsl --shutdown' in Windows PowerShell and re-run this script." >&2
fi

echo "[reactorgrid] Building web dashboard..."
(cd "${REPO_ROOT}/web" && npm install && npm run build)

echo "[reactorgrid] Building Rust workspace (release)..."
(cd "${REPO_ROOT}" && cargo build --release --workspace)

echo ""
echo "=== ReactorGrid ready! ==="
echo "Start worker:  ./target/release/reactor-worker"
echo "Start gateway: ./target/release/reactor-gateway"
echo "Open UI:       http://localhost:8080"
echo "Run tests:     cargo test --workspace"
echo "Run bench:     python3 bench/load_bench.py"
