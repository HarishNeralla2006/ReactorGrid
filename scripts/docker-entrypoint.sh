#!/usr/bin/env bash
set -euo pipefail

# Attempt to prepare /sys/fs/cgroup/reactorgrid inside the container when
# running with cgroupns: host and CAP_SYS_ADMIN. Never abort startup if the
# host restricts delegation; reactor-sandbox will report exact enforcement
# status honestly via isolation_audit.
CGROUP_ROOT="${REACTOR_CGROUP_ROOT:-/sys/fs/cgroup/reactorgrid}"
if [[ -f /sys/fs/cgroup/cgroup.controllers ]]; then
  for ctrl in cpu memory pids; do
    if grep -qw "${ctrl}" /sys/fs/cgroup/cgroup.controllers; then
      echo "+${ctrl}" > /sys/fs/cgroup/cgroup.subtree_control 2>/dev/null || true
    fi
  done
  if mkdir -p "${CGROUP_ROOT}" 2>/dev/null; then
    for ctrl in cpu memory pids; do
      if [[ -f "${CGROUP_ROOT}/cgroup.controllers" ]] && grep -qw "${ctrl}" "${CGROUP_ROOT}/cgroup.controllers"; then
        echo "+${ctrl}" > "${CGROUP_ROOT}/cgroup.subtree_control" 2>/dev/null || true
      fi
    done
    echo "[entrypoint] cgroups v2 root ready: ${CGROUP_ROOT} (controllers: $(cat "${CGROUP_ROOT}/cgroup.subtree_control" 2>/dev/null || echo 'none'))"
  else
    echo "[entrypoint] WARNING: Could not create ${CGROUP_ROOT}; isolation_audit will report cgroup_v2_active=false" >&2
  fi
else
  echo "[entrypoint] WARNING: cgroups v2 not mounted at /sys/fs/cgroup; isolation_audit will report cgroup_v2_active=false" >&2
fi

mkdir -p "${REACTOR_WORK_ROOT:-/tmp/reactorgrid}"

exec "$@"
