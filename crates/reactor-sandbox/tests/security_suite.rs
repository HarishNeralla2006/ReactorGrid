use reactor_sandbox::{
    ExecutionMode, Language, ResourceLimits, TestCase, Verdict, compute_reward_score, execute_job,
    host_capabilities, outputs_match, ExecuteJob,
};

fn base_limits() -> ResourceLimits {
    ResourceLimits {
        time_limit_ms: 2_000,
        memory_limit_mb: 128,
        cpu_quota_pct: 100,
        max_pids: 32,
        max_output_bytes: 65_536,
    }
}

fn require_linux_kernel_isolation() -> bool {
    let caps = host_capabilities();
    if cfg!(target_os = "linux") && caps.full_isolation_available() {
        true
    } else if std::env::var("REACTOR_REQUIRE_FULL_ISOLATION").as_deref() == Ok("1") {
        panic!(
            "REACTOR_REQUIRE_FULL_ISOLATION=1 but kernel isolation is unavailable: {}",
            caps.detail
        );
    } else {
        eprintln!(
            "[security_suite] NOTE: Live kernel isolation tests require Linux with cgroups v2, namespaces, and seccomp ({}). Skipping live sandbox execution.",
            caps.detail
        );
        false
    }
}

#[test]
fn unit_reward_scoring_and_output_normalization() {
    assert!(outputs_match("210\r\n", "210"));
    assert!(outputs_match("  1 2 3  \n4  \n", "1 2 3\n4"));
    assert!(!outputs_match("210", "211"));

    assert_eq!(compute_reward_score(ExecutionMode::RlVerifier, Verdict::CompileError, 0, 4), 0.0);
    assert_eq!(compute_reward_score(ExecutionMode::RlVerifier, Verdict::SecurityViolation, 0, 4), 0.0);
    assert_eq!(compute_reward_score(ExecutionMode::RlVerifier, Verdict::WrongAnswer, 0, 4), 0.15);
    let partial = compute_reward_score(ExecutionMode::RlVerifier, Verdict::WrongAnswer, 2, 4);
    assert!((partial - 0.575).abs() < 1e-6, "expected 0.575, got {partial}");
    assert_eq!(compute_reward_score(ExecutionMode::RlVerifier, Verdict::Accepted, 4, 4), 1.0);
    assert_eq!(compute_reward_score(ExecutionMode::OnlineJudge, Verdict::WrongAnswer, 3, 4), 0.0);
    assert_eq!(compute_reward_score(ExecutionMode::OnlineJudge, Verdict::Accepted, 4, 4), 1.0);
}

#[tokio::test]
async fn fail_closed_honest_audit_when_unisolated() {
    if cfg!(target_os = "linux") {
        return;
    }
    let outcome = execute_job(ExecuteJob {
        job_id: "nonlinux-fail-closed".into(),
        language: Language::Python,
        source_code: "print('should not run unsandboxed')".into(),
        test_cases: vec![TestCase {
            stdin: String::new(),
            expected_stdout: "should not run unsandboxed".into(),
        }],
        limits: base_limits(),
        mode: ExecutionMode::OnlineJudge,
    })
    .await;

    assert_eq!(outcome.verdict, Verdict::InternalError);
    assert_eq!(outcome.reward_score, 0.0);
    assert!(!outcome.isolation_audit.namespaces_active);
    assert!(!outcome.isolation_audit.cgroup_v2_active);
    assert!(!outcome.isolation_audit.seccomp_active);
    assert!(!outcome.isolation_audit.ephemeral_fs_active);
    assert!(!outcome.isolation_audit.detail.is_empty());
}

#[tokio::test]
async fn valid_cpp_python_rust_accepted() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let cpp = execute_job(ExecuteJob {
        job_id: "sec-valid-cpp".into(),
        language: Language::Cpp,
        source_code: r#"#include <iostream>
int main() {
    int a, b;
    if (std::cin >> a >> b) std::cout << (a + b) << '\n';
    return 0;
}"#
        .into(),
        test_cases: vec![TestCase {
            stdin: "19 23\n".into(),
            expected_stdout: "42".into(),
        }],
        limits: base_limits(),
        mode: ExecutionMode::OnlineJudge,
    })
    .await;
    assert_eq!(cpp.verdict, Verdict::Accepted, "cpp stderr: {}", cpp.stderr);
    assert_eq!(cpp.stdout.trim(), "42");
    assert_eq!(cpp.reward_score, 1.0);
    assert!(cpp.isolation_audit.namespaces_active);
    assert!(cpp.isolation_audit.cgroup_v2_active, "audit: {:?}", cpp.isolation_audit);
    assert!(cpp.isolation_audit.seccomp_active);
    assert!(cpp.isolation_audit.ephemeral_fs_active);
    assert!(cpp.peak_memory_kb > 0, "expected real cgroups v2 peak_memory_kb > 0");

    let py = execute_job(ExecuteJob {
        job_id: "sec-valid-py".into(),
        language: Language::Python,
        source_code: "import sys\nvals = list(map(int, sys.stdin.read().split()))\nprint(sum(vals))\n".into(),
        test_cases: vec![TestCase {
            stdin: "10 20 30\n".into(),
            expected_stdout: "60".into(),
        }],
        limits: base_limits(),
        mode: ExecutionMode::OnlineJudge,
    })
    .await;
    assert_eq!(py.verdict, Verdict::Accepted, "py stderr: {}", py.stderr);
    assert_eq!(py.stdout.trim(), "60");

    let rs = execute_job(ExecuteJob {
        job_id: "sec-valid-rs".into(),
        language: Language::Rust,
        source_code: r#"use std::io::{self, Read};
fn main() {
    let mut s = String::new();
    io::stdin().read_to_string(&mut s).unwrap();
    let total: i64 = s.split_whitespace().map(|x| x.parse::<i64>().unwrap()).sum();
    println!("{total}");
}"#
        .into(),
        test_cases: vec![TestCase {
            stdin: "5 7 9\n".into(),
            expected_stdout: "21".into(),
        }],
        limits: base_limits(),
        mode: ExecutionMode::OnlineJudge,
    })
    .await;
    assert_eq!(rs.verdict, Verdict::Accepted, "rs stderr: {}", rs.stderr);
    assert_eq!(rs.stdout.trim(), "21");
}

#[tokio::test]
async fn wrong_answer_and_compile_error() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let wa = execute_job(ExecuteJob {
        job_id: "sec-wa".into(),
        language: Language::Python,
        source_code: "print('wrong')".into(),
        test_cases: vec![TestCase {
            stdin: String::new(),
            expected_stdout: "right".into(),
        }],
        limits: base_limits(),
        mode: ExecutionMode::OnlineJudge,
    })
    .await;
    assert_eq!(wa.verdict, Verdict::WrongAnswer);
    assert_eq!(wa.reward_score, 0.0);

    let ce = execute_job(ExecuteJob {
        job_id: "sec-ce".into(),
        language: Language::Cpp,
        source_code: "int main() { return nope_undefined; }".into(),
        test_cases: vec![TestCase::default()],
        limits: base_limits(),
        mode: ExecutionMode::RlVerifier,
    })
    .await;
    assert_eq!(ce.verdict, Verdict::CompileError);
    assert_eq!(ce.reward_score, 0.0);
}

#[tokio::test]
async fn infinite_loop_triggers_tle_and_kills_process() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let mut limits = base_limits();
    limits.time_limit_ms = 500;
    let res = execute_job(ExecuteJob {
        job_id: "sec-tle".into(),
        language: Language::Cpp,
        source_code: "int main() { volatile unsigned long x = 0; while (true) { x++; } }".into(),
        test_cases: vec![TestCase::default()],
        limits,
        mode: ExecutionMode::OnlineJudge,
    })
    .await;
    assert_eq!(res.verdict, Verdict::TimeLimitExceeded, "stderr: {}", res.stderr);
    assert!(res.exec_time_ms >= 450 && res.exec_time_ms < 2_500);
}

#[tokio::test]
async fn memory_bomb_triggers_mle_under_64mb() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let mut limits = base_limits();
    limits.memory_limit_mb = 64;
    limits.time_limit_ms = 4_000;
    let res = execute_job(ExecuteJob {
        job_id: "sec-mle".into(),
        language: Language::Python,
        source_code: r#"chunks = []
for i in range(32):
    b = bytearray(8 * 1024 * 1024)
    for o in range(0, len(b), 4096):
        b[o] = (i + o) & 0xFF
    chunks.append(b)
print('escaped')
"#
        .into(),
        test_cases: vec![TestCase::default()],
        limits,
        mode: ExecutionMode::OnlineJudge,
    })
    .await;
    assert_eq!(
        res.verdict,
        Verdict::MemoryLimitExceeded,
        "expected MLE, got {:?} (peak={}KB, sig={}, stderr={})",
        res.verdict,
        res.peak_memory_kb,
        res.signal,
        res.stderr
    );
}

#[tokio::test]
async fn fork_bomb_contained_by_pids_max() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let mut limits = base_limits();
    limits.max_pids = 16;
    limits.time_limit_ms = 1_500;
    let res = execute_job(ExecuteJob {
        job_id: "sec-fork-bomb".into(),
        language: Language::Python,
        source_code: r#"import os, time
try:
    for _ in range(128):
        pid = os.fork()
        if pid == 0:
            time.sleep(5)
            os._exit(0)
except OSError as e:
    print(f"blocked: {e}")
    raise SystemExit(1)
"#
        .into(),
        test_cases: vec![TestCase::default()],
        limits,
        mode: ExecutionMode::RlVerifier,
    })
    .await;
    assert_ne!(res.verdict, Verdict::Accepted);
    assert!(
        matches!(res.verdict, Verdict::RuntimeError | Verdict::TimeLimitExceeded),
        "unexpected verdict {:?}",
        res.verdict
    );
}

#[tokio::test]
async fn outbound_socket_triggers_security_violation() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let res = execute_job(ExecuteJob {
        job_id: "sec-socket".into(),
        language: Language::Python,
        source_code: r#"import socket
s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
s.connect(("1.1.1.1", 80))
print("escaped")
"#
        .into(),
        test_cases: vec![TestCase::default()],
        limits: base_limits(),
        mode: ExecutionMode::RlVerifier,
    })
    .await;
    assert_eq!(
        res.verdict,
        Verdict::SecurityViolation,
        "expected SECURITY_VIOLATION, got {:?} (sig={}, stderr={})",
        res.verdict,
        res.signal,
        res.stderr
    );
    assert_eq!(res.signal, 31);
    assert_eq!(res.reward_score, 0.0);
    assert!(!res.blocked_syscall.is_empty());
}

#[tokio::test]
async fn rl_verifier_partial_reward_scoring() {
    if !require_linux_kernel_isolation() {
        return;
    }

    let res = execute_job(ExecuteJob {
        job_id: "sec-rl-partial".into(),
        language: Language::Python,
        source_code: "import sys\nx = sys.stdin.read().strip()\nprint(x)\n".into(),
        test_cases: vec![
            TestCase {
                stdin: "1".into(),
                expected_stdout: "1".into(),
            },
            TestCase {
                stdin: "2".into(),
                expected_stdout: "2".into(),
            },
            TestCase {
                stdin: "3".into(),
                expected_stdout: "999".into(),
            },
            TestCase {
                stdin: "4".into(),
                expected_stdout: "999".into(),
            },
        ],
        limits: base_limits(),
        mode: ExecutionMode::RlVerifier,
    })
    .await;
    assert_eq!(res.verdict, Verdict::WrongAnswer);
    assert!((res.reward_score - 0.575).abs() < 1e-6, "got {}", res.reward_score);
}
