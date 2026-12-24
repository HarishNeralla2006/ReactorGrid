#!/usr/bin/env python3
"""ReactorGrid Load & Teardown Benchmark Harness.

Fires concurrent Python and C++ jobs against POST /v1/execute at multiple
concurrency levels (default: 8 and 16), verifies zero orphaned cgroups v2
directories or ephemeral workspaces afterward (on Linux), and prints a
formatted Markdown results table.

Zero third-party Python packages required (stdlib only).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import pathlib
import sys
import time
import urllib.error
import urllib.request
from typing import Any, Dict, List

PYTHON_PAYLOAD = {
    "language": "PYTHON",
    "mode": "ONLINE_JUDGE",
    "source_code": (
        "import sys\n"
        "nums = list(map(int, sys.stdin.read().split()))\n"
        "print(sum(nums))\n"
    ),
    "test_cases": [{"stdin": "1 2 3 4 5 6 7 8 9 10\n", "expected_stdout": "55"}],
    "limits": {
        "time_limit_ms": 2000,
        "memory_limit_mb": 128,
        "cpu_quota_pct": 100,
        "max_pids": 32,
        "max_output_bytes": 65536,
    },
}

CPP_PAYLOAD = {
    "language": "CPP",
    "mode": "ONLINE_JUDGE",
    "source_code": (
        "#include <iostream>\n"
        "int main() {\n"
        "    long long x = 0, s = 0;\n"
        "    while (std::cin >> x) s += x;\n"
        "    std::cout << s << '\\n';\n"
        "    return 0;\n"
        "}\n"
    ),
    "test_cases": [{"stdin": "10 20 30 40 50\n", "expected_stdout": "150"}],
    "limits": {
        "time_limit_ms": 2000,
        "memory_limit_mb": 128,
        "cpu_quota_pct": 100,
        "max_pids": 32,
        "max_output_bytes": 65536,
    },
}


def percentile(values: List[float], q: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    idx = int(round((len(ordered) - 1) * q))
    return ordered[min(max(idx, 0), len(ordered) - 1)]


def submit_job(url: str, payload: Dict[str, Any], job_id: str) -> Dict[str, Any]:
    body = dict(payload)
    body["job_id"] = job_id
    req = urllib.request.Request(
        f"{url.rstrip('/')}/v1/execute",
        data=json.dumps(body).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        return json.loads(resp.read().decode("utf-8"))


def run_stage(url: str, total: int, concurrency: int) -> Dict[str, Any]:
    start = time.perf_counter()
    results: List[Dict[str, Any]] = []
    errors = 0

    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as pool:
        futures = []
        for i in range(total):
            payload = PYTHON_PAYLOAD if i % 2 == 0 else CPP_PAYLOAD
            futures.append(pool.submit(submit_job, url, payload, f"bench-c{concurrency}-{i}"))

        for fut in concurrent.futures.as_completed(futures):
            try:
                results.append(fut.result())
            except Exception as exc:  # noqa: BLE001
                errors += 1
                if errors <= 3:
                    print(f"[bench] request error: {exc}", file=sys.stderr)

    wall_s = max(time.perf_counter() - start, 1e-6)
    compile_ms = [float(r["compile_time_ms"]) for r in results]
    exec_ms = [float(r["exec_time_ms"]) for r in results]
    teardown_ms = [float(r["teardown_time_ms"]) for r in results]
    peak_kb = [float(r["peak_memory_kb"]) for r in results]
    accepted = sum(1 for r in results if r.get("verdict") == "ACCEPTED")

    return {
        "concurrency": concurrency,
        "total": total,
        "completed": len(results),
        "accepted": accepted,
        "errors": errors,
        "wall_s": wall_s,
        "eps": len(results) / wall_s,
        "compile": (percentile(compile_ms, 0.5), percentile(compile_ms, 0.95), percentile(compile_ms, 0.99)),
        "exec": (percentile(exec_ms, 0.5), percentile(exec_ms, 0.95), percentile(exec_ms, 0.99)),
        "teardown": (percentile(teardown_ms, 0.5), percentile(teardown_ms, 0.95), percentile(teardown_ms, 0.99)),
        "peak_kb": (percentile(peak_kb, 0.5), percentile(peak_kb, 0.95), max(peak_kb) if peak_kb else 0.0),
    }


def check_orphans() -> Dict[str, int]:
    orphans = {"cgroup_dirs": 0, "work_dirs": 0}
    cg_root = pathlib.Path(os.environ.get("REACTOR_CGROUP_ROOT", "/sys/fs/cgroup/reactorgrid"))
    work_root = pathlib.Path(os.environ.get("REACTOR_WORK_ROOT", "/tmp/reactorgrid"))
    if cg_root.is_dir():
        orphans["cgroup_dirs"] = sum(
            1 for p in cg_root.iterdir() if p.is_dir() and p.name.startswith("job_")
        )
    if work_root.is_dir():
        orphans["work_dirs"] = sum(
            1 for p in work_root.iterdir() if p.is_dir() and p.name.startswith("job_")
        )
    return orphans


def main() -> int:
    parser = argparse.ArgumentParser(description="ReactorGrid load & teardown benchmark")
    parser.add_argument("--url", default="http://127.0.0.1:8080", help="Gateway base URL")
    parser.add_argument("--total", type=int, default=200, help="Jobs per concurrency level")
    parser.add_argument(
        "--concurrency",
        type=int,
        nargs="+",
        default=[8, 16],
        help="Concurrency levels to benchmark (default: 8 16)",
    )
    args = parser.parse_args()

    print(f"Benchmarking ReactorGrid at {args.url} ({args.total} mixed Python/C++ jobs per stage)...\n")
    rows = []
    for c in args.concurrency:
        rows.append(run_stage(args.url, args.total, c))

    print("| Concurrency | Accepted / Total | Sustained Throughput (exec/s) | Compile p50/p95/p99 (ms) | Exec p50/p95/p99 (ms) | Teardown p50/p95/p99 (ms) | Peak RAM p50/p95/max (KB) |")
    print("| :---: | :---: | :---: | :---: | :---: | :---: | :---: |")
    for r in rows:
        print(
            f"| {r['concurrency']} "
            f"| {r['accepted']} / {r['total']} (err={r['errors']}) "
            f"| **{r['eps']:.2f}** "
            f"| {r['compile'][0]:.1f} / {r['compile'][1]:.1f} / {r['compile'][2]:.1f} "
            f"| {r['exec'][0]:.1f} / {r['exec'][1]:.1f} / {r['exec'][2]:.1f} "
            f"| {r['teardown'][0]:.1f} / {r['teardown'][1]:.1f} / {r['teardown'][2]:.1f} "
            f"| {r['peak_kb'][0]:.0f} / {r['peak_kb'][1]:.0f} / {r['peak_kb'][2]:.0f} |"
        )

    orphans = check_orphans()
    print(
        f"\nOrphan Audit: cgroup_dirs={orphans['cgroup_dirs']}, work_dirs={orphans['work_dirs']}"
    )
    if orphans["cgroup_dirs"] != 0 or orphans["work_dirs"] != 0:
        print("WARNING: Non-zero orphaned sandbox artifacts detected!", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
