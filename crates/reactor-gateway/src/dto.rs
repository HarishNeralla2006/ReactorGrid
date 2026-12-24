use serde::{Deserialize, Serialize};

use reactor_proto::{
    BatchVerifyRequest, BatchVerifyResponse, ExecuteRequest, ExecuteResponse, ExecutionMode,
    IsolationAudit, Language, PoolStatusResponse, RecentExecution, ResourceLimits, TestCase,
    TestCaseResult, Verdict, WorkerSlot, WorkerState,
};

#[derive(Debug, Clone, Deserialize)]
pub struct HttpResourceLimits {
    #[serde(default = "default_time_limit_ms")]
    pub time_limit_ms: u32,
    #[serde(default = "default_memory_limit_mb")]
    pub memory_limit_mb: u32,
    #[serde(default = "default_cpu_quota_pct")]
    pub cpu_quota_pct: u32,
    #[serde(default = "default_max_pids")]
    pub max_pids: u32,
    #[serde(default = "default_max_output_bytes")]
    pub max_output_bytes: u32,
}

fn default_time_limit_ms() -> u32 {
    2_000
}
fn default_memory_limit_mb() -> u32 {
    128
}
fn default_cpu_quota_pct() -> u32 {
    100
}
fn default_max_pids() -> u32 {
    32
}
fn default_max_output_bytes() -> u32 {
    65_536
}

impl Default for HttpResourceLimits {
    fn default() -> Self {
        Self {
            time_limit_ms: default_time_limit_ms(),
            memory_limit_mb: default_memory_limit_mb(),
            cpu_quota_pct: default_cpu_quota_pct(),
            max_pids: default_max_pids(),
            max_output_bytes: default_max_output_bytes(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct HttpTestCase {
    #[serde(default)]
    pub stdin: String,
    #[serde(default)]
    pub expected_stdout: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HttpExecuteRequest {
    #[serde(default)]
    pub job_id: String,
    pub language: String,
    pub source_code: String,
    #[serde(default)]
    pub test_cases: Vec<HttpTestCase>,
    #[serde(default)]
    pub limits: HttpResourceLimits,
    #[serde(default = "default_mode")]
    pub mode: String,
}

fn default_mode() -> String {
    "ONLINE_JUDGE".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct HttpBatchVerifyRequest {
    #[serde(default)]
    pub batch_id: String,
    pub jobs: Vec<HttpExecuteRequest>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpIsolationAudit {
    pub namespaces_active: bool,
    pub cgroup_v2_active: bool,
    pub seccomp_active: bool,
    pub ephemeral_fs_active: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpTestCaseResult {
    pub index: u32,
    pub verdict: &'static str,
    pub exec_time_ms: u32,
    pub peak_memory_kb: u64,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub signal: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpExecuteResponse {
    pub job_id: String,
    pub verdict: &'static str,
    pub reward_score: f64,
    pub compile_time_ms: u32,
    pub exec_time_ms: u32,
    pub teardown_time_ms: u32,
    pub peak_memory_kb: u64,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub signal: i32,
    pub blocked_syscall: String,
    pub isolation_audit: HttpIsolationAudit,
    pub case_results: Vec<HttpTestCaseResult>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpBatchVerifyResponse {
    pub batch_id: String,
    pub results: Vec<HttpExecuteResponse>,
    pub pass_rate: f64,
    pub mean_reward: f64,
    pub total_time_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpWorkerSlot {
    pub slot_id: u32,
    pub state: &'static str,
    pub job_id: String,
    pub language: &'static str,
    pub elapsed_ms: u64,
    pub last_verdict: &'static str,
    pub jobs_completed: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpRecentExecution {
    pub job_id: String,
    pub language: &'static str,
    pub mode: &'static str,
    pub verdict: &'static str,
    pub reward_score: f64,
    pub compile_time_ms: u32,
    pub exec_time_ms: u32,
    pub teardown_time_ms: u32,
    pub peak_memory_kb: u64,
    pub blocked_syscall: String,
    pub isolation_audit: HttpIsolationAudit,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HttpPoolStatusResponse {
    pub worker_connected: bool,
    pub error: Option<String>,
    pub total_workers: u32,
    pub busy_workers: u32,
    pub jobs_total: u64,
    pub accepted_total: u64,
    pub rejected_total: u64,
    pub security_violations_total: u64,
    pub mle_total: u64,
    pub tle_total: u64,
    pub throughput_eps: f64,
    pub teardown_p50_ms: f64,
    pub teardown_p95_ms: f64,
    pub teardown_p99_ms: f64,
    pub host_os: String,
    pub cgroup_v2_available: bool,
    pub namespaces_available: bool,
    pub seccomp_available: bool,
    pub slots: Vec<HttpWorkerSlot>,
    pub recent_executions: Vec<HttpRecentExecution>,
}

pub fn parse_language(raw: &str) -> Result<Language, String> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "CPP" | "C++" | "CXX" => Ok(Language::Cpp),
        "PYTHON" | "PY" | "PYTHON3" => Ok(Language::Python),
        "RUST" | "RS" => Ok(Language::Rust),
        other => Err(format!("Unsupported language '{other}' (expected CPP, PYTHON, or RUST)")),
    }
}

pub fn parse_mode(raw: &str) -> Result<ExecutionMode, String> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "ONLINE_JUDGE" | "OJ" => Ok(ExecutionMode::OnlineJudge),
        "RL_VERIFIER" | "RL" => Ok(ExecutionMode::RlVerifier),
        other => Err(format!("Unsupported mode '{other}' (expected ONLINE_JUDGE or RL_VERIFIER)")),
    }
}

pub fn lang_str(v: i32) -> &'static str {
    match Language::try_from(v).unwrap_or(Language::Python) {
        Language::Cpp => "CPP",
        Language::Python => "PYTHON",
        Language::Rust => "RUST",
    }
}

pub fn mode_str(v: i32) -> &'static str {
    match ExecutionMode::try_from(v).unwrap_or(ExecutionMode::OnlineJudge) {
        ExecutionMode::OnlineJudge => "ONLINE_JUDGE",
        ExecutionMode::RlVerifier => "RL_VERIFIER",
    }
}

pub fn verdict_str(v: i32) -> &'static str {
    match Verdict::try_from(v).unwrap_or(Verdict::InternalError) {
        Verdict::Accepted => "ACCEPTED",
        Verdict::WrongAnswer => "WRONG_ANSWER",
        Verdict::TimeLimitExceeded => "TIME_LIMIT_EXCEEDED",
        Verdict::MemoryLimitExceeded => "MEMORY_LIMIT_EXCEEDED",
        Verdict::RuntimeError => "RUNTIME_ERROR",
        Verdict::CompileError => "COMPILE_ERROR",
        Verdict::SecurityViolation => "SECURITY_VIOLATION",
        Verdict::InternalError => "INTERNAL_ERROR",
    }
}

pub fn worker_state_str(v: i32) -> &'static str {
    match WorkerState::try_from(v).unwrap_or(WorkerState::WorkerIdle) {
        WorkerState::WorkerIdle => "IDLE",
        WorkerState::WorkerCompiling => "COMPILING",
        WorkerState::WorkerRunning => "RUNNING",
        WorkerState::WorkerTeardown => "TEARDOWN",
    }
}

pub fn to_proto_execute_req(req: HttpExecuteRequest) -> Result<ExecuteRequest, String> {
    let language = parse_language(&req.language)?;
    let mode = parse_mode(&req.mode)?;
    let job_id = if req.job_id.trim().is_empty() {
        uuid::Uuid::new_v4().to_string()
    } else {
        req.job_id
    };
    Ok(ExecuteRequest {
        job_id,
        language: language as i32,
        source_code: req.source_code,
        test_cases: req
            .test_cases
            .into_iter()
            .map(|tc| TestCase {
                stdin: tc.stdin,
                expected_stdout: tc.expected_stdout,
            })
            .collect(),
        limits: Some(ResourceLimits {
            time_limit_ms: req.limits.time_limit_ms,
            memory_limit_mb: req.limits.memory_limit_mb,
            cpu_quota_pct: req.limits.cpu_quota_pct,
            max_pids: req.limits.max_pids,
            max_output_bytes: req.limits.max_output_bytes,
        }),
        mode: mode as i32,
    })
}

pub fn to_proto_batch_req(req: HttpBatchVerifyRequest) -> Result<BatchVerifyRequest, String> {
    if req.jobs.is_empty() {
        return Err("jobs array must not be empty".to_string());
    }
    if req.jobs.len() > 128 {
        return Err("batch size cannot exceed 128 jobs".to_string());
    }
    let mut jobs = Vec::with_capacity(req.jobs.len());
    for j in req.jobs {
        jobs.push(to_proto_execute_req(j)?);
    }
    let batch_id = if req.batch_id.trim().is_empty() {
        uuid::Uuid::new_v4().to_string()
    } else {
        req.batch_id
    };
    Ok(BatchVerifyRequest { batch_id, jobs })
}

fn audit_to_http(a: Option<IsolationAudit>) -> HttpIsolationAudit {
    let a = a.unwrap_or_default();
    HttpIsolationAudit {
        namespaces_active: a.namespaces_active,
        cgroup_v2_active: a.cgroup_v2_active,
        seccomp_active: a.seccomp_active,
        ephemeral_fs_active: a.ephemeral_fs_active,
        detail: a.detail,
    }
}

pub fn execute_resp_to_http(r: ExecuteResponse) -> HttpExecuteResponse {
    HttpExecuteResponse {
        job_id: r.job_id,
        verdict: verdict_str(r.verdict),
        reward_score: r.reward_score,
        compile_time_ms: r.compile_time_ms,
        exec_time_ms: r.exec_time_ms,
        teardown_time_ms: r.teardown_time_ms,
        peak_memory_kb: r.peak_memory_kb,
        stdout: r.stdout,
        stderr: r.stderr,
        exit_code: r.exit_code,
        signal: r.signal,
        blocked_syscall: r.blocked_syscall,
        isolation_audit: audit_to_http(r.isolation_audit),
        case_results: r
            .case_results
            .into_iter()
            .map(|c: TestCaseResult| HttpTestCaseResult {
                index: c.index,
                verdict: verdict_str(c.verdict),
                exec_time_ms: c.exec_time_ms,
                peak_memory_kb: c.peak_memory_kb,
                stdout: c.stdout,
                stderr: c.stderr,
                exit_code: c.exit_code,
                signal: c.signal,
            })
            .collect(),
    }
}

pub fn batch_resp_to_http(r: BatchVerifyResponse) -> HttpBatchVerifyResponse {
    HttpBatchVerifyResponse {
        batch_id: r.batch_id,
        results: r.results.into_iter().map(execute_resp_to_http).collect(),
        pass_rate: r.pass_rate,
        mean_reward: r.mean_reward,
        total_time_ms: r.total_time_ms,
    }
}

pub fn status_resp_to_http(r: PoolStatusResponse) -> HttpPoolStatusResponse {
    HttpPoolStatusResponse {
        worker_connected: true,
        error: None,
        total_workers: r.total_workers,
        busy_workers: r.busy_workers,
        jobs_total: r.jobs_total,
        accepted_total: r.accepted_total,
        rejected_total: r.rejected_total,
        security_violations_total: r.security_violations_total,
        mle_total: r.mle_total,
        tle_total: r.tle_total,
        throughput_eps: r.throughput_eps,
        teardown_p50_ms: r.teardown_p50_ms,
        teardown_p95_ms: r.teardown_p95_ms,
        teardown_p99_ms: r.teardown_p99_ms,
        host_os: r.host_os,
        cgroup_v2_available: r.cgroup_v2_available,
        namespaces_available: r.namespaces_available,
        seccomp_available: r.seccomp_available,
        slots: r
            .slots
            .into_iter()
            .map(|s: WorkerSlot| HttpWorkerSlot {
                slot_id: s.slot_id,
                state: worker_state_str(s.state),
                job_id: s.job_id,
                language: lang_str(s.language),
                elapsed_ms: s.elapsed_ms,
                last_verdict: verdict_str(s.last_verdict),
                jobs_completed: s.jobs_completed,
            })
            .collect(),
        recent_executions: r
            .recent_executions
            .into_iter()
            .map(|e: RecentExecution| HttpRecentExecution {
                job_id: e.job_id,
                language: lang_str(e.language),
                mode: mode_str(e.mode),
                verdict: verdict_str(e.verdict),
                reward_score: e.reward_score,
                compile_time_ms: e.compile_time_ms,
                exec_time_ms: e.exec_time_ms,
                teardown_time_ms: e.teardown_time_ms,
                peak_memory_kb: e.peak_memory_kb,
                blocked_syscall: e.blocked_syscall,
                isolation_audit: audit_to_http(e.isolation_audit),
                timestamp_ms: e.timestamp_ms,
            })
            .collect(),
    }
}

pub fn disconnected_status(err: String) -> HttpPoolStatusResponse {
    let caps = reactor_sandbox::host_capabilities();
    HttpPoolStatusResponse {
        worker_connected: false,
        error: Some(err),
        total_workers: 0,
        busy_workers: 0,
        jobs_total: 0,
        accepted_total: 0,
        rejected_total: 0,
        security_violations_total: 0,
        mle_total: 0,
        tle_total: 0,
        throughput_eps: 0.0,
        teardown_p50_ms: 0.0,
        teardown_p95_ms: 0.0,
        teardown_p99_ms: 0.0,
        host_os: caps.host_os,
        cgroup_v2_available: false,
        namespaces_available: false,
        seccomp_available: false,
        slots: Vec::new(),
        recent_executions: Vec::new(),
    }
}
