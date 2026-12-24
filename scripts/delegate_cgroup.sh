#!/usr/bin/env bash
set -euo pipefail

# ReactorGrid: Delegate cgroups v2 subtree to a non-root user so reactor-worker
# can enforce hard memory.max, cpu.max, and pids.max quotas without running the
# entire server as root.

CGROUP_ROOT="/sys/fs/cgroup"
DELEGATE_DIR="${REACTOR_CGROUP_ROOT:-${CGROUP_ROOT}/reactorgrid}"
TARGET_USER="${1:-${SUDO_USER:-$(id -un)}}"
TARGET_GROUP="$(id -gn "${TARGET_USER}")"

echo "[reactorgrid] Checking cgroups v2 mount..."
FSTYPE="$(stat -fc %T "${CGROUP_ROOT}" 2>/dev/null || true)"
if [[ "${FSTYPE}" != "cgroup2fs" ]]; then
  echo "[reactorgrid] ERROR: ${CGROUP_ROOT} is '${FSTYPE}', not cgroup2fs." >&2
  echo "  On WSL2, add the following to %USERPROFILE%\\.wslconfig and run 'wsl --shutdown':" >&2
  echo "    [wsl2]" >&2
  echo "    kernelCommandLine = cgroup_no_v1=all systemd.unified_cgroup_hierarchy=1" >&2
  exit 1
fi

echo "[reactorgrid] Available controllers: $(cat "${CGROUP_ROOT}/cgroup.controllers")"

if [[ "${EUID}" -ne 0 ]]; then
  echo "[reactorgrid] Re-running with sudo to configure ${DELEGATE_DIR} for ${TARGET_USER}:${TARGET_GROUP}..."
  exec sudo -E bash "$0" "${TARGET_USER}"
fi

# Enable cpu, memory, and pids controllers in root subtree_control if missing.
SUBTREE_FILE="${CGROUP_ROOT}/cgroup.subtree_control"
AVAILABLE="$(cat "${CGROUP_ROOT}/cgroup.controllers")"
for ctrl in cpu memory pids; do
  if ! grep -qw "${ctrl}" <<< "${AVAILABLE}"; then
    echo "[reactorgrid] WARNING: Kernel controller '${ctrl}' is not exposed in ${CGROUP_ROOT}/cgroup.controllers" >&2
  else
    if ! grep -qw "${ctrl}" "${SUBTREE_FILE}" 2>/dev/null; then
      echo "+${ctrl}" > "${SUBTREE_FILE}" 2>/dev/null || \
        echo "[reactorgrid] WARNING: Could not enable +${ctrl} in ${SUBTREE_FILE} (root cgroup may have processes directly attached)" >&2
    fi
  fi
done

mkdir -p "${DELEGATE_DIR}"
mkdir -p "${DELEGATE_DIR}/supervisor"

# Enable controllers inside the delegated reactorgrid parent cgroup.
DELEGATE_SUBTREE="${DELEGATE_DIR}/cgroup.subtree_control"
for ctrl in cpu memory pids; do
  if grep -qw "${ctrl}" "${DELEGATE_DIR}/cgroup.controllers" 2>/dev/null; then
    echo "+${ctrl}" > "${DELEGATE_SUBTREE}" 2>/dev/null || \
      echo "[reactorgrid] WARNING: Could not enable +${ctrl} in ${DELEGATE_SUBTREE}" >&2
  fi
done

# Delegate parent + supervisor + cgroup.procs so a non-root worker running
# inside ${DELEGATE_DIR}/supervisor owns the lowest common ancestor of
# supervisor/ and job_<uuid>/ (required by cgroups v2 delegation rules).
chown -R "${TARGET_USER}:${TARGET_GROUP}" "${DELEGATE_DIR}"
chmod 775 "${DELEGATE_DIR}" "${DELEGATE_DIR}/supervisor"
if [[ -f "${DELEGATE_DIR}/cgroup.procs" ]]; then
  chown "${TARGET_USER}:${TARGET_GROUP}" "${DELEGATE_DIR}/cgroup.procs"
  chmod 664 "${DELEGATE_DIR}/cgroup.procs"
fi

echo "[reactorgrid] Delegation complete!"
echo "  Path:        ${DELEGATE_DIR}"
echo "  Supervisor:  ${DELEGATE_DIR}/supervisor"
echo "  Owner:       ${TARGET_USER}:${TARGET_GROUP}"
echo "  Controllers: $(cat "${DELEGATE_DIR}/cgroup.controllers" 2>/dev/null || echo 'unavailable')"
echo "  Subtree:     $(cat "${DELEGATE_DIR}/cgroup.subtree_control" 2>/dev/null || echo 'unavailable')"
echo "  Export:      export REACTOR_CGROUP_ROOT=${DELEGATE_DIR}"
echo "  Non-root:    echo \$\$ | sudo tee ${DELEGATE_DIR}/supervisor/cgroup.procs >/dev/null"
