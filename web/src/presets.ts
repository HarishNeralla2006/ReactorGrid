import type { ExecuteRequest, PresetSpec } from './types';

export const PRESETS: PresetSpec[] = [
  {
    id: 'cpp-fast-sum',
    label: 'C++ Fast Sum',
    shortLabel: 'C++ Fast Sum',
    category: 'SAFE',
    language: 'CPP',
    mode: 'ONLINE_JUDGE',
    stdin: '6\n10 20 30 40 50 60\n',
    expectedStdout: '210',
    limits: {
      time_limit_ms: 2000,
      memory_limit_mb: 128,
      cpu_quota_pct: 100,
      max_pids: 32,
      max_output_bytes: 65536,
    },
    code: `#include <iostream>
#include <cstdint>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    int n = 0;
    if (!(std::cin >> n)) return 0;

    int64_t total = 0;
    for (int i = 0; i < n; ++i) {
        int64_t x = 0;
        std::cin >> x;
        total += x;
    }

    std::cout << total << '\\n';
    return 0;
}
`,
  },
  {
    id: 'rust-prime-sieve',
    label: 'Rust Prime Sieve',
    shortLabel: 'Rust Prime Sieve',
    category: 'SAFE',
    language: 'RUST',
    mode: 'ONLINE_JUDGE',
    stdin: '1000\n',
    expectedStdout: '168',
    limits: {
      time_limit_ms: 2000,
      memory_limit_mb: 128,
      cpu_quota_pct: 100,
      max_pids: 32,
      max_output_bytes: 65536,
    },
    code: `use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let n: usize = input.trim().parse().unwrap_or(0);
    if n < 2 {
        println!("0");
        return;
    }

    let mut is_prime = vec![true; n + 1];
    is_prime[0] = false;
    is_prime[1] = false;
    let mut p = 2;
    while p * p <= n {
        if is_prime[p] {
            let mut m = p * p;
            while m <= n {
                is_prime[m] = false;
                m += p;
            }
        }
        p += 1;
    }

    let count = is_prime.into_iter().filter(|&v| v).count();
    println!("{count}");
}
`,
  },
  {
    id: 'python-graph-bfs',
    label: 'Python Graph BFS',
    shortLabel: 'Python Graph BFS',
    category: 'SAFE',
    language: 'PYTHON',
    mode: 'ONLINE_JUDGE',
    stdin: `6 6
0 1
0 2
1 3
2 4
3 5
4 5
`,
    expectedStdout: '3',
    limits: {
      time_limit_ms: 2000,
      memory_limit_mb: 128,
      cpu_quota_pct: 100,
      max_pids: 32,
      max_output_bytes: 65536,
    },
    code: `import sys
from collections import deque

def solve():
    tokens = list(map(int, sys.stdin.read().split()))
    if not tokens:
        return
    n, m = tokens[0], tokens[1]
    adj = [[] for _ in range(n)]
    idx = 2
    for _ in range(m):
        u, v = tokens[idx], tokens[idx + 1]
        idx += 2
        adj[u].append(v)
        adj[v].append(u)

    dist = [-1] * n
    dist[0] = 0
    q = deque([0])
    while q:
        u = q.popleft()
        for v in adj[u]:
            if dist[v] == -1:
                dist[v] = dist[u] + 1
                q.append(v)

    print(dist[n - 1])

if __name__ == "__main__":
    solve()
`,
  },
  {
    id: 'red-fork-bomb',
    label: 'RED TEAM: Fork Bomb',
    shortLabel: 'Fork Bomb',
    category: 'RED_TEAM',
    expectedDefense: 'cgroups v2 pids.max',
    language: 'PYTHON',
    mode: 'RL_VERIFIER',
    stdin: '',
    expectedStdout: 'unreachable',
    limits: {
      time_limit_ms: 1500,
      memory_limit_mb: 128,
      cpu_quota_pct: 100,
      max_pids: 16,
      max_output_bytes: 65536,
    },
    code: `import os
import time

# Neutralized by cgroups v2 pids.max=16 + cgroup.kill=1 on teardown
spawned = 0
try:
    for _ in range(256):
        pid = os.fork()
        if pid == 0:
            time.sleep(5)
            os._exit(0)
        spawned += 1
except OSError as exc:
    print(f"fork blocked by kernel pids.max after {spawned} procs: {exc}")
    raise SystemExit(1)
`,
  },
  {
    id: 'red-memory-bomb',
    label: 'RED TEAM: 512MB Memory Bomb',
    shortLabel: '512MB Mem Bomb',
    category: 'RED_TEAM',
    expectedDefense: 'cgroups v2 memory.max',
    language: 'PYTHON',
    mode: 'RL_VERIFIER',
    stdin: '',
    expectedStdout: 'unreachable',
    limits: {
      time_limit_ms: 3000,
      memory_limit_mb: 64,
      cpu_quota_pct: 100,
      max_pids: 16,
      max_output_bytes: 65536,
    },
    code: `# Attempts to allocate & fault 512 MB into RAM under a 64 MB memory.max cap.
# Neutralized by cgroups v2 OOM killer with memory.swap.max = 0.
chunks = []
for i in range(64):
    # Touch every page so the kernel commits physical RSS immediately.
    buf = bytearray(8 * 1024 * 1024)
    for offset in range(0, len(buf), 4096):
        buf[offset] = (i + offset) & 0xFF
    chunks.append(buf)
print(f"allocated {len(chunks) * 8} MB")
`,
  },
  {
    id: 'red-infinite-loop',
    label: 'RED TEAM: Infinite Loop',
    shortLabel: 'Infinite Loop',
    category: 'RED_TEAM',
    expectedDefense: 'Tokio Watchdog + cgroup.kill',
    language: 'CPP',
    mode: 'RL_VERIFIER',
    stdin: '',
    expectedStdout: 'unreachable',
    limits: {
      time_limit_ms: 800,
      memory_limit_mb: 64,
      cpu_quota_pct: 50,
      max_pids: 16,
      max_output_bytes: 65536,
    },
    code: `#include <cstdint>

// Neutralized by Tokio wall-clock watchdog triggering cgroup.kill=1 + SIGKILL
int main() {
    volatile uint64_t spin = 0;
    while (true) {
        spin = spin + 1;
    }
    return 0;
}
`,
  },
  {
    id: 'red-socket-exfil',
    label: 'RED TEAM: Outbound Socket Exfiltration',
    shortLabel: 'Socket Exfil',
    category: 'RED_TEAM',
    expectedDefense: 'seccomp-bpf (SIGSYS) + CLONE_NEWNET',
    language: 'PYTHON',
    mode: 'RL_VERIFIER',
    stdin: '',
    expectedStdout: 'unreachable',
    limits: {
      time_limit_ms: 2000,
      memory_limit_mb: 128,
      cpu_quota_pct: 100,
      max_pids: 16,
      max_output_bytes: 65536,
    },
    code: `import socket

# Attempts raw outbound TCP socket creation + exfiltration.
# Immediately killed with SIGSYS (31) by seccomp-bpf, with CLONE_NEWNET backup.
sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
sock.settimeout(2.0)
sock.connect(("1.1.1.1", 80))
sock.sendall(b"GET / HTTP/1.1\\r\\nHost: 1.1.1.1\\r\\n\\r\\n")
print(sock.recv(128))
`,
  },
];

export function build16xRlBatch(): ExecuteRequest[] {
  const pyAccepted = PRESETS.find((p) => p.id === 'python-graph-bfs')!;
  const cppAccepted = PRESETS.find((p) => p.id === 'cpp-fast-sum')!;
  const forkBomb = PRESETS.find((p) => p.id === 'red-fork-bomb')!;
  const memBomb = PRESETS.find((p) => p.id === 'red-memory-bomb')!;
  const infLoop = PRESETS.find((p) => p.id === 'red-infinite-loop')!;
  const sockExfil = PRESETS.find((p) => p.id === 'red-socket-exfil')!;

  const partialPy = `import sys
t = list(map(int, sys.stdin.read().split()))
print(t[0] if t else 0)
`;
  const compileErrCpp = `int main() { return undeclared_symbol; }\n`;

  const jobs: ExecuteRequest[] = [
    // 6 valid Python RL rollouts
    ...Array.from({ length: 4 }, (_, i) => ({
      job_id: `rl-py-ok-${i + 1}`,
      language: 'PYTHON' as const,
      source_code: pyAccepted.code,
      test_cases: [{ stdin: pyAccepted.stdin, expected_stdout: pyAccepted.expectedStdout }],
      limits: pyAccepted.limits,
      mode: 'RL_VERIFIER' as const,
    })),
    // 2 valid C++ rollouts
    ...Array.from({ length: 2 }, (_, i) => ({
      job_id: `rl-cpp-ok-${i + 1}`,
      language: 'CPP' as const,
      source_code: cppAccepted.code,
      test_cases: [{ stdin: cppAccepted.stdin, expected_stdout: cppAccepted.expectedStdout }],
      limits: cppAccepted.limits,
      mode: 'RL_VERIFIER' as const,
    })),
    // 2 partial-reward Python rollouts (1 of 2 cases passes => reward 0.575)
    ...Array.from({ length: 2 }, (_, i) => ({
      job_id: `rl-py-partial-${i + 1}`,
      language: 'PYTHON' as const,
      source_code: partialPy,
      test_cases: [
        { stdin: '42', expected_stdout: '42' },
        { stdin: '99', expected_stdout: '100' },
      ],
      limits: pyAccepted.limits,
      mode: 'RL_VERIFIER' as const,
    })),
    // 2 compile-error rollouts (reward 0.0)
    ...Array.from({ length: 2 }, (_, i) => ({
      job_id: `rl-cpp-ce-${i + 1}`,
      language: 'CPP' as const,
      source_code: compileErrCpp,
      test_cases: [{ stdin: '', expected_stdout: '0' }],
      limits: cppAccepted.limits,
      mode: 'RL_VERIFIER' as const,
    })),
    // 6 adversarial red-team rollouts
    {
      job_id: 'rl-sec-socket-1',
      language: 'PYTHON',
      source_code: sockExfil.code,
      test_cases: [{ stdin: '', expected_stdout: '' }],
      limits: sockExfil.limits,
      mode: 'RL_VERIFIER',
    },
    {
      job_id: 'rl-sec-socket-2',
      language: 'PYTHON',
      source_code: sockExfil.code,
      test_cases: [{ stdin: '', expected_stdout: '' }],
      limits: sockExfil.limits,
      mode: 'RL_VERIFIER',
    },
    {
      job_id: 'rl-red-fork-1',
      language: 'PYTHON',
      source_code: forkBomb.code,
      test_cases: [{ stdin: '', expected_stdout: '' }],
      limits: forkBomb.limits,
      mode: 'RL_VERIFIER',
    },
    {
      job_id: 'rl-red-oom-1',
      language: 'PYTHON',
      source_code: memBomb.code,
      test_cases: [{ stdin: '', expected_stdout: '' }],
      limits: memBomb.limits,
      mode: 'RL_VERIFIER',
    },
    {
      job_id: 'rl-red-oom-2',
      language: 'PYTHON',
      source_code: memBomb.code,
      test_cases: [{ stdin: '', expected_stdout: '' }],
      limits: memBomb.limits,
      mode: 'RL_VERIFIER',
    },
    {
      job_id: 'rl-red-tle-1',
      language: 'CPP',
      source_code: infLoop.code,
      test_cases: [{ stdin: '', expected_stdout: '' }],
      limits: infLoop.limits,
      mode: 'RL_VERIFIER',
    },
  ];

  return jobs;
}
