use std::time::Instant;

use uuid::Uuid;

use crate::cgroup::probe_cgroup_v2;
use crate::error::SandboxError;
use crate::namespaces::probe_namespaces_available;
use crate::seccomp::probe_seccomp_available;
use crate::types::{
    ExecuteJob, ExecuteOutcome, ExecutionMode, HostCapabilities, IsolationAudit, TestCase, Verdict,
};

/// Inspect live host kernel capabilities for honest telemetry reporting.
pub fn host_capabilities() -> HostCapabilities {
    let cg = probe_cgroup_v2();
    let (ns_ok, ns_detail) = probe_namespaces_available();
    let (seccomp_ok, seccomp_detail) = probe_seccomp_available();

    let mut notes = Vec::new();
    if !ns_ok {
        notes.push(ns_detail);
    }
    if !cg.available {
        notes.push(cg.detail);
    }
    if !seccomp_ok {
        notes.push(seccomp_detail);
    }

    let detail = if notes.is_empty() {
        "All Linux kernel isolation layers ready (namespaces, cgroups v2, seccomp-bpf)".to_string()
    } else {
        notes.join(" | ")
    };

    HostCapabilities {
        host_os: format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
        cgroup_v2_available: cg.available,
        namespaces_available: ns_ok,
        seccomp_available: seccomp_ok,
        detail,
    }
}

/// Normalize line endings and trim trailing whitespace for Online Judge output comparison.
pub fn outputs_match(actual: &str, expected: &str) -> bool {
    let norm = |s: &str| -> String {
        s.replace("\r\n", "\n")
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    };
    norm(actual) == norm(expected)
}

/// Compute continuous reward score for GRPO/PPO RL verification loops.
pub fn compute_reward_score(
    mode: ExecutionMode,
    overall_verdict: Verdict,
    passed_cases: usize,
    total_cases: usize,
) -> f64 {
    match overall_verdict {
        Verdict::CompileError | Verdict::SecurityViolation | Verdict::InternalError => 0.0,
        Verdict::Accepted => 1.0,
        _ => match mode {
            ExecutionMode::OnlineJudge => 0.0,
            ExecutionMode::RlVerifier => {
                if total_cases == 0 || passed_cases == 0 {
                    0.15
                } else {
                    (0.15 + 0.85 * (passed_cases as f64 / total_cases as f64)).min(1.0)
                }
            }
        },
    }
}

/// Execute a job inside the authentic Linux kernel sandbox (or fail closed with
/// honest `isolation_audit` telemetry when running outside Linux).
pub async fn execute_job(mut job: ExecuteJob) -> ExecuteOutcome {
    let start_total = Instant::now();
    if job.job_id.trim().is_empty() {
        job.job_id = Uuid::new_v4().to_string();
    }
    job.limits = job.limits.normalized();
    if job.test_cases.is_empty() {
        job.test_cases.push(TestCase::default());
    }

    if job.source_code.len() > 512 * 1024 {
        return ExecuteOutcome {
            job_id: job.job_id,
            verdict: Verdict::InternalError,
            reward_score: 0.0,
            compile_time_ms: 0,
            exec_time_ms: 0,
            teardown_time_ms: start_total.elapsed().as_millis() as u32,
            peak_memory_kb: 0,
            stdout: String::new(),
            stderr: "Source code exceeds 512 KB limit".to_string(),
            exit_code: -1,
            signal: 0,
            blocked_syscall: String::new(),
            isolation_audit: IsolationAudit {
                detail: "Rejected before spawn: source payload too large".to_string(),
                ..Default::default()
            },
            case_results: Vec::new(),
        };
    }

    match tokio::task::spawn_blocking(move || execute_job_blocking(job)).await {
        Ok(outcome) => outcome,
        Err(err) => ExecuteOutcome {
            job_id: "unknown".to_string(),
            verdict: Verdict::InternalError,
            reward_score: 0.0,
            compile_time_ms: 0,
            exec_time_ms: 0,
            teardown_time_ms: 0,
            peak_memory_kb: 0,
            stdout: String::new(),
            stderr: format!("sandbox worker thread failed: {err}"),
            exit_code: -1,
            signal: 0,
            blocked_syscall: String::new(),
            isolation_audit: IsolationAudit {
                detail: "Worker join error".to_string(),
                ..Default::default()
            },
            case_results: Vec::new(),
        },
    }
}

#[cfg(target_os = "linux")]
fn execute_job_blocking(job: ExecuteJob) -> ExecuteOutcome {
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    use crate::cgroup::JobCgroup;
    use crate::languages::LanguagePipeline;
    use crate::namespaces::platform::{spawn_isolated, wait_pid_with_timeout};
    use crate::rootfs::{EphemeralWorkspace, platform::RootfsMountPlan};
    use crate::seccomp::platform::compile_sandbox_filter;
    use crate::types::{ResourceLimits, TestCaseResult};

    let tag = job.job_id.clone();
    let pipeline = LanguagePipeline::for_language(job.language, job.limits.memory_limit_mb);

    let mut workspace = match EphemeralWorkspace::create(&tag) {
        Ok(ws) => ws,
        Err(e) => return internal_error(&job.job_id, e, IsolationAudit::default()),
    };

    if let Err(e) = pipeline.write_source(workspace.work_dir(), &job.source_code) {
        let td = workspace.teardown();
        return ExecuteOutcome {
            job_id: job.job_id,
            verdict: Verdict::InternalError,
            reward_score: 0.0,
            compile_time_ms: 0,
            exec_time_ms: 0,
            teardown_time_ms: td,
            peak_memory_kb: 0,
            stdout: String::new(),
            stderr: format!("Failed to write source file: {e}"),
            exit_code: -1,
            signal: 0,
            blocked_syscall: String::new(),
            isolation_audit: IsolationAudit {
                detail: "Workspace source write failed".to_string(),
                ..Default::default()
            },
            case_results: Vec::new(),
        };
    }

    // Step 1: Compile (C++ / Rust) under strict timeout and dedicated cgroups v2 memory cap.
    let mut compile_time_ms: u32 = 0;
    let mut peak_memory_kb: u64 = 0;

    if let (Some(compiler), Some(compile_timeout)) = (pipeline.compile_program, pipeline.compile_timeout) {
        let compile_start = Instant::now();
        let compile_limits = ResourceLimits {
            time_limit_ms: compile_timeout.as_millis() as u32,
            memory_limit_mb: pipeline.compile_memory_mb,
            cpu_quota_pct: 100,
            max_pids: 64,
            max_output_bytes: job.limits.max_output_bytes,
        };
        let mut compile_cg = JobCgroup::create(&format!("c_{tag}"), &compile_limits).ok();

        let spawned = Command::new(compiler)
            .args(&pipeline.compile_args)
            .current_dir(workspace.work_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();

        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                if let Some(ref mut cg) = compile_cg {
                    let _ = cg.kill_and_remove();
                }
                let td = workspace.teardown();
                return ExecuteOutcome {
                    job_id: job.job_id,
                    verdict: Verdict::CompileError,
                    reward_score: 0.0,
                    compile_time_ms: compile_start.elapsed().as_millis() as u32,
                    exec_time_ms: 0,
                    teardown_time_ms: td,
                    peak_memory_kb: 0,
                    stdout: String::new(),
                    stderr: format!("Compiler '{compiler}' unavailable: {e}"),
                    exit_code: -1,
                    signal: 0,
                    blocked_syscall: String::new(),
                    isolation_audit: IsolationAudit {
                        cgroup_v2_active: compile_cg.as_ref().is_some_and(|c| c.is_fully_enforced()),
                        detail: format!("Compiler invocation failed for {compiler}"),
                        ..Default::default()
                    },
                    case_results: Vec::new(),
                };
            }
        };

        if let Some(ref cg) = compile_cg {
            let _ = cg.add_pid(child.id());
        }

        let max_out = job.limits.max_output_bytes as usize;
        let out_pipe = child.stdout.take();
        let err_pipe = child.stderr.take();
        let out_thread = thread::spawn(move || {
            out_pipe.map(|r| read_capped(r, max_out)).unwrap_or_default()
        });
        let err_thread = thread::spawn(move || {
            err_pipe.map(|r| read_capped(r, max_out)).unwrap_or_default()
        });

        let deadline = Instant::now() + compile_timeout;
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        if let Some(ref cg) = compile_cg {
                            cg.kill_all();
                        }
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break None,
            }
        };

        let compile_stdout = out_thread.join().unwrap_or_default();
        let compile_stderr = err_thread.join().unwrap_or_default();
        compile_time_ms = compile_start.elapsed().as_millis() as u32;

        let cgroup_active = compile_cg.as_ref().is_some_and(|c| c.is_fully_enforced());
        let oom = compile_cg
            .as_ref()
            .map(|c| c.read_oom_kill_count())
            .unwrap_or(0);
        if let Some(ref cg) = compile_cg {
            peak_memory_kb = peak_memory_kb.max(cg.read_memory_peak_kb());
        }
        if let Some(ref mut cg) = compile_cg {
            let _ = cg.kill_and_remove();
        }

        let ok = !timed_out && oom == 0 && status.as_ref().is_some_and(|s| s.success());
        if !ok {
            let td = workspace.teardown();
            let msg = if timed_out {
                format!("Compilation exceeded {}s timeout\n{}", compile_timeout.as_secs(), compile_stderr)
            } else if oom > 0 {
                format!("Compilation exceeded {}MB memory limit\n{}", compile_limits.memory_limit_mb, compile_stderr)
            } else {
                compile_stderr
            };
            return ExecuteOutcome {
                job_id: job.job_id,
                verdict: Verdict::CompileError,
                reward_score: 0.0,
                compile_time_ms,
                exec_time_ms: 0,
                teardown_time_ms: td,
                peak_memory_kb,
                stdout: compile_stdout,
                stderr: msg,
                exit_code: status.and_then(|s| s.code()).unwrap_or(-1),
                signal: 0,
                blocked_syscall: String::new(),
                isolation_audit: IsolationAudit {
                    cgroup_v2_active: cgroup_active,
                    detail: "Compilation failed or exceeded compile budget".to_string(),
                    ..Default::default()
                },
                case_results: Vec::new(),
            };
        }
    }

    // Step 2: Pre-compile seccomp-bpf program and rootfs mount plan before forking.
    let bpf_prog = match compile_sandbox_filter() {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!(error = %e, "seccomp filter compilation failed; audit will report false");
            None
        }
    };

    let mount_plan = match RootfsMountPlan::build(
        workspace.rootfs_dir(),
        workspace.work_dir(),
        job.limits.memory_limit_mb,
    ) {
        Ok(plan) => plan,
        Err(e) => {
            let td = workspace.teardown();
            return ExecuteOutcome {
                job_id: job.job_id,
                verdict: Verdict::InternalError,
                reward_score: 0.0,
                compile_time_ms,
                exec_time_ms: 0,
                teardown_time_ms: td,
                peak_memory_kb,
                stdout: String::new(),
                stderr: format!("Failed to prepare rootfs mount plan: {e}"),
                exit_code: -1,
                signal: 0,
                blocked_syscall: String::new(),
                isolation_audit: IsolationAudit {
                    detail: e.to_string(),
                    ..Default::default()
                },
                case_results: Vec::new(),
            };
        }
    };

    let env_vars = vec![
        "PATH=/usr/local/bin:/usr/bin:/bin".to_string(),
        "HOME=/work".to_string(),
        "TMPDIR=/tmp".to_string(),
        "LANG=C.UTF-8".to_string(),
        "PYTHONDONTWRITEBYTECODE=1".to_string(),
    ];

    // Step 3: Execute every test case inside its own ephemeral PID/NET/MNT/IPC/UTS
    // namespace + leaf cgroups v2 node + seccomp-bpf filter.
    let mut case_results = Vec::with_capacity(job.test_cases.len());
    let mut overall_verdict = Verdict::Accepted;
    let mut total_exec_ms: u32 = 0;
    let mut total_teardown_ms: u32 = 0;
    let mut passed_cases: usize = 0;
    let mut first_stdout = String::new();
    let mut first_stderr = String::new();
    let mut final_exit_code = 0i32;
    let mut final_signal = 0i32;
    let mut blocked_syscall = String::new();
    let mut audit = IsolationAudit::default();
    let mut userns_used = false;
    let mut audit_notes: Vec<String> = Vec::new();
    let max_out = job.limits.max_output_bytes as usize;

    for (idx, tc) in job.test_cases.iter().enumerate() {
        let mut cg = match JobCgroup::create(&format!("{tag}_{idx}"), &job.limits) {
            Ok(c) => Some(c),
            Err(e) => {
                if idx == 0 {
                    audit_notes.push(format!("cgroups v2 unavailable: {e}"));
                }
                None
            }
        };

        let child = match spawn_isolated(
            pipeline.exec_program,
            &pipeline.exec_args,
            &mount_plan,
            cg.as_ref(),
            bpf_prog.as_ref(),
            &job.limits,
            &env_vars,
        ) {
            Ok(c) => c,
            Err(e) => {
                let td_start = Instant::now();
                if let Some(ref mut c) = cg {
                    let _ = c.kill_and_remove();
                }
                total_teardown_ms = total_teardown_ms.saturating_add(td_start.elapsed().as_millis() as u32);
                let td_ws = workspace.teardown();
                total_teardown_ms = total_teardown_ms.saturating_add(td_ws);
                return ExecuteOutcome {
                    job_id: job.job_id,
                    verdict: Verdict::InternalError,
                    reward_score: 0.0,
                    compile_time_ms,
                    exec_time_ms: total_exec_ms,
                    teardown_time_ms: total_teardown_ms,
                    peak_memory_kb,
                    stdout: first_stdout,
                    stderr: format!("spawn_isolated failed: {e}"),
                    exit_code: -1,
                    signal: 0,
                    blocked_syscall,
                    isolation_audit: audit,
                    case_results,
                };
            }
        };

        // Record honest per-layer isolation flags from the child telemetry pipe
        // and verify the child PID was genuinely attached to the leaf cgroup.
        let cg_attached = cg.as_ref().is_some_and(|c| c.is_attached());
        let cg_active = cg.as_ref().is_some_and(|c| c.is_fully_enforced()) && cg_attached;
        audit.namespaces_active = child.telemetry.namespaces_active;
        audit.ephemeral_fs_active = child.telemetry.ephemeral_fs_active;
        audit.seccomp_active = child.telemetry.seccomp_active;
        audit.cgroup_v2_active = cg_active;
        userns_used = child.telemetry.userns_used;

        if idx == 0 {
            if !audit.namespaces_active {
                audit_notes.push("namespaces inactive (unshare denied)".to_string());
            }
            if !audit.ephemeral_fs_active {
                audit_notes.push("ephemeral rootfs jail inactive (using cwd fallback)".to_string());
            }
            if !audit.seccomp_active {
                audit_notes.push("seccomp-bpf inactive".to_string());
            }
            if let Some(ref c) = cg {
                if !cg_attached {
                    audit_notes.push("cgroup.procs attach denied (worker must reside under delegated supervisor cgroup)".to_string());
                } else if !c.is_fully_enforced() {
                    audit_notes.push(format!("cgroups partial: {}", c.detail));
                }
            }
        }

        // Write stdin asynchronously on a short-lived thread so large inputs cannot deadlock.
        let stdin_bytes = tc.stdin.clone().into_bytes();
        let stdin_fd = child.stdin_fd;
        let stdin_thread = thread::spawn(move || {
            let mut f = unsafe { File::from_raw_fd(stdin_fd) };
            let _ = f.write_all(&stdin_bytes);
        });

        let stdout_fd = child.stdout_fd;
        let stderr_fd = child.stderr_fd;
        let stdout_thread = thread::spawn(move || {
            let f = unsafe { File::from_raw_fd(stdout_fd) };
            read_capped(f, max_out)
        });
        let stderr_thread = thread::spawn(move || {
            let f = unsafe { File::from_raw_fd(stderr_fd) };
            read_capped(f, max_out)
        });

        let cg_kill_path = cg.as_ref().map(|c| c.path().to_path_buf());
        let (exit_code, signal, timed_out, exec_ms) = wait_pid_with_timeout(
            child.shim_pid,
            Duration::from_millis(u64::from(job.limits.time_limit_ms)),
            move || {
                if let Some(p) = cg_kill_path {
                    let _ = std::fs::write(p.join("cgroup.kill"), b"1");
                }
            },
        );

        // Ensure cgroup has zero surviving processes before reaping pipe readers.
        let td_start = Instant::now();
        let mut case_peak_kb = 0u64;
        let mut oom_kills = 0u64;
        let mut pids_hits = 0u64;
        if let Some(ref mut c) = cg {
            case_peak_kb = c.read_memory_peak_kb();
            oom_kills = c.read_oom_kill_count();
            pids_hits = c.read_pids_max_hits();
            let _ = c.kill_and_remove();
        }
        total_teardown_ms = total_teardown_ms.saturating_add(td_start.elapsed().as_millis() as u32);

        let _ = stdin_thread.join();
        let case_stdout = stdout_thread.join().unwrap_or_default();
        let mut case_stderr = stderr_thread.join().unwrap_or_default();

        total_exec_ms = total_exec_ms.saturating_add(exec_ms);
        peak_memory_kb = peak_memory_kb.max(case_peak_kb);

        let mem_limit_kb = u64::from(job.limits.memory_limit_mb) * 1024;
        let verdict = if signal == libc::SIGSYS {
            blocked_syscall = "SIGSYS (31) — seccomp-bpf killed forbidden syscall".to_string();
            if case_stderr.is_empty() {
                case_stderr = "Security violation: process terminated with SIGSYS (31) by seccomp-bpf filter.".to_string();
            }
            Verdict::SecurityViolation
        } else if oom_kills > 0 || (signal == libc::SIGKILL && mem_limit_kb > 0 && case_peak_kb >= (mem_limit_kb * 95) / 100) {
            if case_stderr.is_empty() {
                case_stderr = format!(
                    "Killed by cgroups v2 OOM guard (memory.max={} MB, oom_kill={}, peak={} KB).",
                    job.limits.memory_limit_mb, oom_kills, case_peak_kb
                );
            }
            Verdict::MemoryLimitExceeded
        } else if timed_out {
            if pids_hits > 0 {
                case_stderr = format!(
                    "Process burst contained by cgroups v2 pids.max={} ({pids_hits} blocked forks); terminated by watchdog at {} ms.",
                    job.limits.max_pids, job.limits.time_limit_ms
                );
            } else if case_stderr.is_empty() {
                case_stderr = format!(
                    "Time limit exceeded ({} ms); killed via cgroup.kill + SIGKILL.",
                    job.limits.time_limit_ms
                );
            }
            Verdict::TimeLimitExceeded
        } else if child.telemetry.exec_failed {
            if case_stderr.is_empty() {
                case_stderr = format!(
                    "Failed to exec '{}' inside sandbox (code={})",
                    pipeline.exec_program, child.telemetry.detail_code
                );
            }
            Verdict::RuntimeError
        } else if signal != 0 || exit_code != 0 {
            if pids_hits > 0 {
                case_stderr.push_str(&format!(
                    "\n[reactorgrid] Fork bomb contained by cgroups v2 pids.max={} ({pids_hits} max events).",
                    job.limits.max_pids
                ));
            }
            Verdict::RuntimeError
        } else if outputs_match(&case_stdout, &tc.expected_stdout) {
            Verdict::Accepted
        } else {
            Verdict::WrongAnswer
        };

        if verdict == Verdict::Accepted {
            passed_cases += 1;
        } else if overall_verdict == Verdict::Accepted {
            overall_verdict = verdict;
            final_exit_code = exit_code;
            final_signal = signal;
            first_stdout = case_stdout.clone();
            first_stderr = case_stderr.clone();
        }

        if idx == 0 && overall_verdict == Verdict::Accepted {
            first_stdout = case_stdout.clone();
            first_stderr = case_stderr.clone();
            final_exit_code = exit_code;
            final_signal = signal;
        }

        case_results.push(TestCaseResult {
            index: idx as u32,
            verdict,
            exec_time_ms: exec_ms,
            peak_memory_kb: case_peak_kb,
            stdout: case_stdout,
            stderr: case_stderr,
            exit_code,
            signal,
        });

        // Short-circuit fatal non-wrong-answer verdicts in Online Judge mode.
        if job.mode == ExecutionMode::OnlineJudge
            && matches!(
                verdict,
                Verdict::SecurityViolation | Verdict::TimeLimitExceeded | Verdict::MemoryLimitExceeded
            )
        {
            break;
        }
    }

    total_teardown_ms = total_teardown_ms.saturating_add(workspace.teardown());

    audit.detail = if audit_notes.is_empty() {
        format!(
            "All 4 Linux kernel guards active (userns={}, pids.max={}, memory.max={}MB, cpu.max={}%)",
            userns_used,
            job.limits.max_pids,
            job.limits.memory_limit_mb,
            job.limits.cpu_quota_pct
        )
    } else {
        format!("DEGRADED: {}", audit_notes.join("; "))
    };

    let reward_score =
        compute_reward_score(job.mode, overall_verdict, passed_cases, job.test_cases.len());

    ExecuteOutcome {
        job_id: job.job_id,
        verdict: overall_verdict,
        reward_score,
        compile_time_ms,
        exec_time_ms: total_exec_ms,
        teardown_time_ms: total_teardown_ms,
        peak_memory_kb,
        stdout: first_stdout,
        stderr: first_stderr,
        exit_code: final_exit_code,
        signal: final_signal,
        blocked_syscall,
        isolation_audit: audit,
        case_results,
    }
}

#[cfg(target_os = "linux")]
fn read_capped<R: std::io::Read>(mut reader: R, max_bytes: usize) -> String {
    let mut kept = Vec::with_capacity(max_bytes.min(8_192));
    let mut buf = [0u8; 4_096];
    let mut truncated = false;

    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if kept.len() < max_bytes {
                    let remaining = max_bytes - kept.len();
                    let take = remaining.min(n);
                    kept.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                    // Keep draining so the sandboxed child does not block on a full pipe.
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }

    let mut out = String::from_utf8_lossy(&kept).into_owned();
    if truncated {
        out.push_str("\n...[output truncated at max_output_bytes]");
    }
    out
}

#[cfg(target_os = "linux")]
fn internal_error(job_id: &str, err: SandboxError, audit: IsolationAudit) -> ExecuteOutcome {
    ExecuteOutcome {
        job_id: job_id.to_string(),
        verdict: Verdict::InternalError,
        reward_score: 0.0,
        compile_time_ms: 0,
        exec_time_ms: 0,
        teardown_time_ms: 0,
        peak_memory_kb: 0,
        stdout: String::new(),
        stderr: err.to_string(),
        exit_code: -1,
        signal: 0,
        blocked_syscall: String::new(),
        isolation_audit: audit,
        case_results: Vec::new(),
    }
}

/// Fail-closed behavior on non-Linux hosts (Windows/macOS).
///
/// ReactorGrid NEVER silently pretends kernel isolation is active or executes
/// untrusted attack payloads unsandboxed on the host OS.
#[cfg(not(target_os = "linux"))]
fn execute_job_blocking(job: ExecuteJob) -> ExecuteOutcome {
    let caps = host_capabilities();
    let _ = SandboxError::PlatformUnavailable(caps.detail.clone());
    ExecuteOutcome {
        job_id: job.job_id,
        verdict: Verdict::InternalError,
        reward_score: 0.0,
        compile_time_ms: 0,
        exec_time_ms: 0,
        teardown_time_ms: 0,
        peak_memory_kb: 0,
        stdout: String::new(),
        stderr: format!(
            "Refused to execute untrusted code unsandboxed on '{}'. Run ReactorGrid inside WSL2 Ubuntu (scripts/setup_wsl2.ps1) or Docker (docker compose up --build) for authentic Linux namespaces, cgroups v2, seccomp-bpf, and ephemeral rootfs isolation.",
            std::env::consts::OS
        ),
        exit_code: -1,
        signal: 0,
        blocked_syscall: String::new(),
        isolation_audit: IsolationAudit {
            namespaces_active: false,
            cgroup_v2_active: false,
            seccomp_active: false,
            ephemeral_fs_active: false,
            detail: caps.detail,
        },
        case_results: Vec::new(),
    }
}
