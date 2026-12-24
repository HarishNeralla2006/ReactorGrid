# ReactorGrid

Deterministic, Linux kernel-isolated code execution sandbox in Rust for AI agents (RL code verification / GRPO / PPO rollouts) and online judges, complete with a live **Reactor Control Room** telemetry dashboard.

---

## Architecture

```mermaid
flowchart LR
    UI["Web Dashboard<br/>(Vite + React + Tailwind)"] -->|"HTTP POST /v1/execute<br/>POST /v1/batch-verify<br/>WS /v1/telemetry (4 Hz)"| GW["reactor-gateway<br/>(Axum HTTP + WS + /metrics)"]
    RL["AI Agent / RL Loop<br/>or Benchmark Harness"] -->|"REST JSON"| GW
    GW -->|"tonic gRPC<br/>ReactorWorker"| WK["reactor-worker<br/>(Tokio Semaphore Pool + DashMap)"]
    WK --> SB["reactor-sandbox<br/>(Linux Kernel Isolation Engine)"]
    subgraph Kernel["Per-Job Ephemeral Kernel Jail"]
        NS["Namespaces<br/>PID · NET · MNT · IPC · UTS · USER"]
        CG["cgroups v2<br/>memory.max · cpu.max · pids.max · cgroup.kill"]
        SC["seccomp-bpf<br/>24 Blocked Syscalls -> SIGSYS (31)"]
        FS["Ephemeral RootFS<br/>RO Bind + tmpfs /work + pivot_root"]
    end
    SB --> NS
    SB --> CG
    SB --> SC
    SB --> FS
```

### Cargo Workspace Layout

| Crate | Purpose |
| :--- | :--- |
| `crates/reactor-proto` | Shared `proto/reactor.proto` contract (`tonic` 0.14 + `tonic-prost` + `prost`). Uses system `protoc` when present and falls back to `protoc-bin-vendored`. |
| `crates/reactor-sandbox` | Authentic Linux kernel sandbox (`namespaces.rs`, `cgroup.rs`, `seccomp.rs`, `rootfs.rs`, `languages.rs`, `runner.rs`). Enforces honest `isolation_audit` telemetry and fails closed on non-Linux hosts. |
| `crates/reactor-worker` | Async Tokio + gRPC worker pool with bounded `Semaphore`, `DashMap` slot state, parallel `BatchVerify` fan-out via `JoinSet`, and rolling teardown quantiles. |
| `crates/reactor-gateway` | Public Axum HTTP + WebSocket API gateway (`/v1/execute`, `/v1/batch-verify`, `/v1/status`, `/v1/telemetry`, `/health`, `/metrics`) plus static `web/dist` hosting. |
| `web/` | **Reactor Control Room** dashboard (Vite + React 19 + TypeScript + Tailwind CSS) with 7 one-click safe/red-team presets, live 4 Hz worker telemetry, and 16x RL batch stress test. |
| `bench/load_bench.py` | Stdlib-only concurrent load & teardown benchmark with post-run cgroup/workspace orphan verification. |

---

## Security Threat Model

| Attack Vector | Kernel Defense Layer | Enforcement Mechanism | Verdict |
| :--- | :--- | :--- | :--- |
| Fork bomb (`os.fork()` loop) | `cgroups v2` | `pids.max` caps task count immediately; `cgroup.kill = 1` reaps all descendants | `RUNTIME_ERROR` / `TIME_LIMIT_EXCEEDED` |
| Memory exhaustion (512 MB alloc under 64 MB cap) | `cgroups v2` | `memory.max` + `memory.swap.max = 0`; `memory.events` `oom_kill` detection | `MEMORY_LIMIT_EXCEEDED` |
| Infinite loop / CPU stall | Tokio watchdog + `cgroups v2` | Async wall-clock deadline fires `cgroup.kill = 1` + `SIGKILL`; `cpu.max` throttles quota | `TIME_LIMIT_EXCEEDED` |
| Outbound TCP socket / data exfiltration | `seccomp-bpf` + `CLONE_NEWNET` | `socket`, `connect`, `bind`, `listen`, `accept`, `accept4`, `sendto`, `recvfrom` killed with `SIGSYS (31)`; isolated netns has zero egress | `SECURITY_VIOLATION` |
| Sandbox escape / privilege escalation | `seccomp-bpf` + `CLONE_NEWUSER` | `mount`, `umount2`, `ptrace`, `process_vm_readv/writev`, `reboot`, `kexec_load`, `init_module`, `finit_module`, `chroot`, `pivot_root`, `setuid`, `setgid`, `bpf`, `io_uring_setup`, `keyctl` killed via `KillProcess` + `PR_SET_NO_NEW_PRIVS` | `SECURITY_VIOLATION` |
| Host filesystem tampering | `CLONE_NEWNS` + Ephemeral RootFS | Read-only bind mounts for `/usr`, `/lib`, `/bin`, `/etc/*`; size-capped `tmpfs` `/tmp`; `pivot_root` (or `chroot` fallback); deterministic reverse unmount & wipe | Isolated + zero residue |
| Output flooding (stdout OOM) | Gateway/Runner Pipe Guard | Non-blocking capped reader (`max_output_bytes`, default `64 KB`) drains excess bytes safely | Truncated cleanly |

---

## Honest Enforcement Telemetry

ReactorGrid never fakes kernel isolation. Every `ExecuteResponse` includes an `isolation_audit` object:

```json
{
  "namespaces_active": true,
  "cgroup_v2_active": true,
  "seccomp_active": true,
  "ephemeral_fs_active": true,
  "detail": "All 4 Linux kernel guards active (userns=true, pids.max=32, memory.max=128MB, cpu.max=100%)"
}
```

When run outside Linux (e.g., native Windows), ReactorGrid reports all four flags as `false`, explains the host limitation, and fails closed instead of executing untrusted code unsandboxed.

---

## Quickstart

### Option A: Docker Compose (Recommended Cross-Platform)

```bash
docker compose up --build
```

Open `http://localhost:8080`. The `reactor-worker` container runs with `cgroup: host`, `cap_add: [SYS_ADMIN]`, and `security_opt: [seccomp=unconfined]` so inner sandboxes can create ephemeral leaf cgroups and apply their own strict `seccomp-bpf` filters.

### Option B: WSL2 Ubuntu 24.04 (From Native Windows PowerShell)

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup_wsl2.ps1
```

On native Linux/WSL2 Ubuntu directly:

```bash
chmod +x scripts/setup_wsl2.sh scripts/delegate_cgroup.sh
./scripts/setup_wsl2.sh
```

To delegate cgroups v2 to a non-root user manually (including the `supervisor/` leaf cgroup required by cgroups v2 common-ancestor delegation rules):

```bash
./scripts/delegate_cgroup.sh "$USER"
export REACTOR_CGROUP_ROOT=/sys/fs/cgroup/reactorgrid
echo $$ | sudo tee /sys/fs/cgroup/reactorgrid/supervisor/cgroup.procs >/dev/null
```

### Start Services Manually (2 Commands)

```bash
# Terminal 1 — gRPC Kernel Sandbox Worker Pool (:50051)
./target/release/reactor-worker --addr 0.0.0.0:50051

# Terminal 2 — HTTP + WebSocket Gateway + Dashboard (:8080)
./target/release/reactor-gateway --addr 0.0.0.0:8080 --worker-url http://127.0.0.1:50051 --static-dir web/dist
```

Open `http://localhost:8080`.

---

## Security Test Suite & Benchmark

Run the automated kernel security & escape-attempt test suite (inside Linux / WSL2 / Docker):

```bash
cargo test --workspace
```

Run the 200-job concurrent Python/C++ load & teardown benchmark:

```bash
python3 bench/load_bench.py --url http://127.0.0.1:8080 --total 200 --concurrency 8 16
```

### Measured Benchmark Results (Ubuntu 24.04, Linux 7.0.0-1020-azure)

Captured from GitHub Actions run [`51643196118`](https://github.com/HarishNeralla2006/ReactorGrid/actions/runs/51643196118) running **non-root** with all 4 Linux kernel guards active (`userns=true`, `namespaces_active=true`, `cgroup_v2_active=true`, `seccomp_active=true`, `ephemeral_fs_active=true`), 4 worker slots, and 200 mixed Python/C++ jobs per concurrency level:

| Concurrency | Accepted / Total | Sustained Throughput (exec/s) | Compile p50/p95/p99 (ms) | Exec p50/p95/p99 (ms) | Teardown p50/p95/p99 (ms) | Peak RAM p50/p95/max (KB) |
| :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 8 | 200 / 200 (err=0) | **14.81** | 479.0 / 520.0 / 548.0 | 10.0 / 16.0 / 18.0 | 0.0 / 1.0 / 3.0 | 15388 / 54328 / 54500 |
| 16 | 200 / 200 (err=0) | **14.94** | 466.0 / 510.0 / 712.0 | 9.0 / 14.0 / 18.0 | 0.0 / 1.0 / 4.0 | 15392 / 54408 / 54588 |

- **Orphan Audit:** `cgroup_dirs=0, work_dirs=0`
- **Single Python probe (`42`):** `exec_time_ms=10`, `teardown_time_ms=0`, `peak_memory_kb=3300`
- **Security Test Suite (`REACTOR_REQUIRE_FULL_ISOLATION=1`):** `9 passed; 0 failed` in `0.81s` (real `g++`, `python3 -I -S`, `rustc -O`, TLE watchdog, 64 MB cgroups v2 MLE, `pids.max=16` fork bomb containment, and `seccomp-bpf` `SIGSYS (31)` socket block)
- **Production Docker Build:** Passed (`ubuntu:24.04` multi-stage image)

---

## API Reference

- `POST /v1/execute` — Single Online Judge or RL Verifier execution
- `POST /v1/batch-verify` — Parallel rollout batch evaluation (`pass_rate`, `mean_reward`, `total_time_ms`)
- `GET /v1/status` — Live worker pool slots, aggregate verdicts, throughput, and teardown quantiles
- `WS /v1/telemetry` — 4 Hz live WebSocket telemetry stream
- `GET /health` — Gateway + upstream worker health check
- `GET /metrics` — Prometheus text exposition format metrics

---

## License

MIT — Target repository: `HarishNeralla2006/ReactorGrid`.
