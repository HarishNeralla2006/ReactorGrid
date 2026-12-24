use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dashmap::DashMap;
use tokio::sync::{RwLock, Semaphore};
use tokio::task::JoinSet;
use tonic::{Request, Response, Status};
use uuid::Uuid;

use reactor_proto::{
    BatchVerifyRequest, BatchVerifyResponse, ExecuteRequest, ExecuteResponse, ExecutionMode,
    IsolationAudit, Language, PoolStatusRequest, PoolStatusResponse, ReactorWorker,
    RecentExecution, ResourceLimits, TestCase, TestCaseResult, Verdict, WorkerSlot, WorkerState,
};
use reactor_sandbox::{HostCapabilities, execute_job, host_capabilities};

const MAX_RECENT_EXECUTIONS: usize = 50;
const MAX_LATENCY_WINDOW: usize = 1_000;
const THROUGHPUT_WINDOW_SECS: u64 = 15;

#[derive(Debug, Clone)]
pub struct WorkerSlotState {
    pub slot_id: u32,
    pub state: WorkerState,
    pub job_id: String,
    pub language: Language,
    pub started_at: Option<Instant>,
    pub last_verdict: Verdict,
    pub jobs_completed: u64,
}

impl WorkerSlotState {
    fn idle(slot_id: u32) -> Self {
        Self {
            slot_id,
            state: WorkerState::WorkerIdle,
            job_id: String::new(),
            language: Language::Python,
            started_at: None,
            last_verdict: Verdict::Accepted,
            jobs_completed: 0,
        }
    }

    fn to_proto(&self) -> WorkerSlot {
        WorkerSlot {
            slot_id: self.slot_id,
            state: self.state as i32,
            job_id: self.job_id.clone(),
            language: self.language as i32,
            elapsed_ms: self
                .started_at
                .map(|s| s.elapsed().as_millis() as u64)
                .unwrap_or(0),
            last_verdict: self.last_verdict as i32,
            jobs_completed: self.jobs_completed,
        }
    }
}

#[derive(Clone)]
pub struct ReactorWorkerService {
    inner: Arc<PoolInner>,
}

struct PoolInner {
    total_workers: usize,
    semaphore: Arc<Semaphore>,
    idle_slots: Arc<tokio::sync::Mutex<VecDeque<u32>>>,
    slots: Arc<DashMap<u32, WorkerSlotState>>,
    jobs_total: AtomicU64,
    accepted_total: AtomicU64,
    rejected_total: AtomicU64,
    security_violations_total: AtomicU64,
    mle_total: AtomicU64,
    tle_total: AtomicU64,
    teardown_window_ms: Arc<RwLock<VecDeque<u32>>>,
    completion_timestamps: Arc<RwLock<VecDeque<Instant>>>,
    recent_executions: Arc<RwLock<VecDeque<RecentExecution>>>,
    host_caps: HostCapabilities,
}

impl ReactorWorkerService {
    pub fn new(worker_count: usize) -> Self {
        Self {
            inner: Arc::new(PoolInner::new(worker_count)),
        }
    }
}

impl PoolInner {
    fn new(worker_count: usize) -> Self {
        let total_workers = worker_count.clamp(1, 256);
        let slots = Arc::new(DashMap::with_capacity(total_workers));
        let mut queue = VecDeque::with_capacity(total_workers);
        for id in 0..total_workers as u32 {
            slots.insert(id, WorkerSlotState::idle(id));
            queue.push_back(id);
        }

        let host_caps = host_capabilities();
        tracing::info!(
            workers = total_workers,
            host_os = %host_caps.host_os,
            cgroup_v2 = host_caps.cgroup_v2_available,
            namespaces = host_caps.namespaces_available,
            seccomp = host_caps.seccomp_available,
            detail = %host_caps.detail,
            "initialized reactor worker pool"
        );

        Self {
            total_workers,
            semaphore: Arc::new(Semaphore::new(total_workers)),
            idle_slots: Arc::new(tokio::sync::Mutex::new(queue)),
            slots,
            jobs_total: AtomicU64::new(0),
            accepted_total: AtomicU64::new(0),
            rejected_total: AtomicU64::new(0),
            security_violations_total: AtomicU64::new(0),
            mle_total: AtomicU64::new(0),
            tle_total: AtomicU64::new(0),
            teardown_window_ms: Arc::new(RwLock::new(VecDeque::with_capacity(MAX_LATENCY_WINDOW))),
            completion_timestamps: Arc::new(RwLock::new(VecDeque::with_capacity(1_024))),
            recent_executions: Arc::new(RwLock::new(VecDeque::with_capacity(MAX_RECENT_EXECUTIONS))),
            host_caps,
        }
    }

    async fn acquire_slot(&self, job_id: &str, language: Language) -> (tokio::sync::OwnedSemaphorePermit, u32) {
        let permit = self
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .expect("worker pool semaphore closed");
        let slot_id = {
            let mut q = self.idle_slots.lock().await;
            q.pop_front().unwrap_or(0)
        };
        if let Some(mut entry) = self.slots.get_mut(&slot_id) {
            entry.state = match language {
                Language::Cpp | Language::Rust => WorkerState::WorkerCompiling,
                Language::Python => WorkerState::WorkerRunning,
            };
            entry.job_id = job_id.to_string();
            entry.language = language;
            entry.started_at = Some(Instant::now());
        }
        (permit, slot_id)
    }

    fn set_slot_state(&self, slot_id: u32, state: WorkerState) {
        if let Some(mut entry) = self.slots.get_mut(&slot_id) {
            entry.state = state;
        }
    }

    async fn release_slot(&self, slot_id: u32, last_verdict: Verdict) {
        if let Some(mut entry) = self.slots.get_mut(&slot_id) {
            entry.state = WorkerState::WorkerIdle;
            entry.job_id.clear();
            entry.started_at = None;
            entry.last_verdict = last_verdict;
            entry.jobs_completed += 1;
        }
        let mut q = self.idle_slots.lock().await;
        q.push_back(slot_id);
    }

    async fn execute_single(&self, req: ExecuteRequest) -> ExecuteResponse {
        let job_id = if req.job_id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            req.job_id.clone()
        };
        let proto_lang = Language::try_from(req.language).unwrap_or(Language::Python);
        let proto_mode = ExecutionMode::try_from(req.mode).unwrap_or(ExecutionMode::OnlineJudge);

        let (_permit, slot_id) = self.acquire_slot(&job_id, proto_lang).await;

        let domain_job = proto_to_domain_job(&job_id, req, proto_lang, proto_mode);
        self.set_slot_state(
            slot_id,
            match proto_lang {
                Language::Cpp | Language::Rust => WorkerState::WorkerCompiling,
                Language::Python => WorkerState::WorkerRunning,
            },
        );

        let outcome = execute_job(domain_job).await;
        self.set_slot_state(slot_id, WorkerState::WorkerTeardown);

        let resp = domain_to_proto_response(outcome);
        let proto_verdict = Verdict::try_from(resp.verdict).unwrap_or(Verdict::InternalError);

        self.record_metrics(&resp, proto_lang, proto_mode, proto_verdict)
            .await;
        self.release_slot(slot_id, proto_verdict).await;

        resp
    }

    async fn record_metrics(
        &self,
        resp: &ExecuteResponse,
        language: Language,
        mode: ExecutionMode,
        verdict: Verdict,
    ) {
        self.jobs_total.fetch_add(1, Ordering::Relaxed);
        match verdict {
            Verdict::Accepted => {
                self.accepted_total.fetch_add(1, Ordering::Relaxed);
            }
            Verdict::SecurityViolation => {
                self.security_violations_total.fetch_add(1, Ordering::Relaxed);
                self.rejected_total.fetch_add(1, Ordering::Relaxed);
            }
            Verdict::MemoryLimitExceeded => {
                self.mle_total.fetch_add(1, Ordering::Relaxed);
                self.rejected_total.fetch_add(1, Ordering::Relaxed);
            }
            Verdict::TimeLimitExceeded => {
                self.tle_total.fetch_add(1, Ordering::Relaxed);
                self.rejected_total.fetch_add(1, Ordering::Relaxed);
            }
            _ => {
                self.rejected_total.fetch_add(1, Ordering::Relaxed);
            }
        }

        {
            let mut win = self.teardown_window_ms.write().await;
            if win.len() >= MAX_LATENCY_WINDOW {
                win.pop_front();
            }
            win.push_back(resp.teardown_time_ms);
        }

        let now = Instant::now();
        {
            let mut ts = self.completion_timestamps.write().await;
            ts.push_back(now);
            let cutoff = now
                .checked_sub(std::time::Duration::from_secs(THROUGHPUT_WINDOW_SECS))
                .unwrap_or(now);
            while ts.front().is_some_and(|t| *t < cutoff) {
                ts.pop_front();
            }
        }

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        {
            let mut recent = self.recent_executions.write().await;
            if recent.len() >= MAX_RECENT_EXECUTIONS {
                recent.pop_front();
            }
            recent.push_back(RecentExecution {
                job_id: resp.job_id.clone(),
                language: language as i32,
                mode: mode as i32,
                verdict: verdict as i32,
                reward_score: resp.reward_score,
                compile_time_ms: resp.compile_time_ms,
                exec_time_ms: resp.exec_time_ms,
                teardown_time_ms: resp.teardown_time_ms,
                peak_memory_kb: resp.peak_memory_kb,
                blocked_syscall: resp.blocked_syscall.clone(),
                isolation_audit: resp.isolation_audit.clone(),
                timestamp_ms: now_ms,
            });
        }
    }
}

#[tonic::async_trait]
impl ReactorWorker for ReactorWorkerService {
    async fn execute(
        &self,
        request: Request<ExecuteRequest>,
    ) -> Result<Response<ExecuteResponse>, Status> {
        let req = request.into_inner();
        let resp = self.inner.execute_single(req).await;
        Ok(Response::new(resp))
    }

    async fn batch_verify(
        &self,
        request: Request<BatchVerifyRequest>,
    ) -> Result<Response<BatchVerifyResponse>, Status> {
        let start = Instant::now();
        let req = request.into_inner();
        let batch_id = if req.batch_id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            req.batch_id
        };

        if req.jobs.len() > 128 {
            return Err(Status::invalid_argument(
                "batch_verify supports at most 128 jobs per batch",
            ));
        }

        let total = req.jobs.len();
        let mut join_set = JoinSet::new();
        for (idx, job) in req.jobs.into_iter().enumerate() {
            let inner = Arc::clone(&self.inner);
            join_set.spawn(async move {
                let res = inner.execute_single(job).await;
                (idx, res)
            });
        }

        let mut ordered: Vec<Option<ExecuteResponse>> = vec![None; total];
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((idx, res)) => {
                    ordered[idx] = Some(res);
                }
                Err(e) => {
                    tracing::error!(error = %e, "batch_verify task panicked");
                }
            }
        }

        let results: Vec<ExecuteResponse> = ordered.into_iter().flatten().collect();
        let passed = results
            .iter()
            .filter(|r| r.verdict == Verdict::Accepted as i32)
            .count();
        let sum_reward: f64 = results.iter().map(|r| r.reward_score).sum();
        let denom = results.len().max(1) as f64;

        Ok(Response::new(BatchVerifyResponse {
            batch_id,
            results,
            pass_rate: passed as f64 / denom,
            mean_reward: sum_reward / denom,
            total_time_ms: start.elapsed().as_millis() as u32,
        }))
    }

    async fn get_pool_status(
        &self,
        _request: Request<PoolStatusRequest>,
    ) -> Result<Response<PoolStatusResponse>, Status> {
        let mut slots: Vec<WorkerSlot> =
            self.inner.slots.iter().map(|e| e.value().to_proto()).collect();
        slots.sort_by_key(|s| s.slot_id);
        let busy_workers = slots
            .iter()
            .filter(|s| s.state != WorkerState::WorkerIdle as i32)
            .count() as u32;

        let (p50, p95, p99) = {
            let win = self.inner.teardown_window_ms.read().await;
            let mut vals: Vec<u32> = win.iter().copied().collect();
            vals.sort_unstable();
            (
                percentile(&vals, 0.50),
                percentile(&vals, 0.95),
                percentile(&vals, 0.99),
            )
        };

        let throughput_eps = {
            let mut ts = self.inner.completion_timestamps.write().await;
            let now = Instant::now();
            let cutoff = now
                .checked_sub(std::time::Duration::from_secs(THROUGHPUT_WINDOW_SECS))
                .unwrap_or(now);
            while ts.front().is_some_and(|t| *t < cutoff) {
                ts.pop_front();
            }
            ts.len() as f64 / THROUGHPUT_WINDOW_SECS as f64
        };

        let recent_executions = {
            let recent = self.inner.recent_executions.read().await;
            recent.iter().rev().cloned().collect()
        };

        Ok(Response::new(PoolStatusResponse {
            total_workers: self.inner.total_workers as u32,
            busy_workers,
            jobs_total: self.inner.jobs_total.load(Ordering::Relaxed),
            accepted_total: self.inner.accepted_total.load(Ordering::Relaxed),
            rejected_total: self.inner.rejected_total.load(Ordering::Relaxed),
            security_violations_total: self.inner.security_violations_total.load(Ordering::Relaxed),
            mle_total: self.inner.mle_total.load(Ordering::Relaxed),
            tle_total: self.inner.tle_total.load(Ordering::Relaxed),
            throughput_eps,
            teardown_p50_ms: p50,
            teardown_p95_ms: p95,
            teardown_p99_ms: p99,
            host_os: self.inner.host_caps.host_os.clone(),
            cgroup_v2_available: self.inner.host_caps.cgroup_v2_available,
            namespaces_available: self.inner.host_caps.namespaces_available,
            seccomp_available: self.inner.host_caps.seccomp_available,
            slots,
            recent_executions,
        }))
    }
}

fn percentile(sorted: &[u32], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[idx.min(sorted.len() - 1)] as f64
}

fn proto_to_domain_job(
    job_id: &str,
    req: ExecuteRequest,
    lang: Language,
    mode: ExecutionMode,
) -> reactor_sandbox::ExecuteJob {
    let limits = req.limits.unwrap_or(ResourceLimits {
        time_limit_ms: 2_000,
        memory_limit_mb: 128,
        cpu_quota_pct: 100,
        max_pids: 32,
        max_output_bytes: 65_536,
    });
    let test_cases: Vec<reactor_sandbox::TestCase> = req
        .test_cases
        .into_iter()
        .map(|tc: TestCase| reactor_sandbox::TestCase {
            stdin: tc.stdin,
            expected_stdout: tc.expected_stdout,
        })
        .collect();

    reactor_sandbox::ExecuteJob {
        job_id: job_id.to_string(),
        language: match lang {
            Language::Cpp => reactor_sandbox::Language::Cpp,
            Language::Python => reactor_sandbox::Language::Python,
            Language::Rust => reactor_sandbox::Language::Rust,
        },
        source_code: req.source_code,
        test_cases,
        limits: reactor_sandbox::ResourceLimits {
            time_limit_ms: limits.time_limit_ms,
            memory_limit_mb: limits.memory_limit_mb,
            cpu_quota_pct: limits.cpu_quota_pct,
            max_pids: limits.max_pids,
            max_output_bytes: limits.max_output_bytes,
        },
        mode: match mode {
            ExecutionMode::OnlineJudge => reactor_sandbox::ExecutionMode::OnlineJudge,
            ExecutionMode::RlVerifier => reactor_sandbox::ExecutionMode::RlVerifier,
        },
    }
}

fn domain_verdict_to_proto(v: reactor_sandbox::Verdict) -> Verdict {
    match v {
        reactor_sandbox::Verdict::Accepted => Verdict::Accepted,
        reactor_sandbox::Verdict::WrongAnswer => Verdict::WrongAnswer,
        reactor_sandbox::Verdict::TimeLimitExceeded => Verdict::TimeLimitExceeded,
        reactor_sandbox::Verdict::MemoryLimitExceeded => Verdict::MemoryLimitExceeded,
        reactor_sandbox::Verdict::RuntimeError => Verdict::RuntimeError,
        reactor_sandbox::Verdict::CompileError => Verdict::CompileError,
        reactor_sandbox::Verdict::SecurityViolation => Verdict::SecurityViolation,
        reactor_sandbox::Verdict::InternalError => Verdict::InternalError,
    }
}

fn domain_to_proto_response(out: reactor_sandbox::ExecuteOutcome) -> ExecuteResponse {
    ExecuteResponse {
        job_id: out.job_id,
        verdict: domain_verdict_to_proto(out.verdict) as i32,
        reward_score: out.reward_score,
        compile_time_ms: out.compile_time_ms,
        exec_time_ms: out.exec_time_ms,
        teardown_time_ms: out.teardown_time_ms,
        peak_memory_kb: out.peak_memory_kb,
        stdout: out.stdout,
        stderr: out.stderr,
        exit_code: out.exit_code,
        signal: out.signal,
        blocked_syscall: out.blocked_syscall,
        isolation_audit: Some(IsolationAudit {
            namespaces_active: out.isolation_audit.namespaces_active,
            cgroup_v2_active: out.isolation_audit.cgroup_v2_active,
            seccomp_active: out.isolation_audit.seccomp_active,
            ephemeral_fs_active: out.isolation_audit.ephemeral_fs_active,
            detail: out.isolation_audit.detail,
        }),
        case_results: out
            .case_results
            .into_iter()
            .map(|c| TestCaseResult {
                index: c.index,
                verdict: domain_verdict_to_proto(c.verdict) as i32,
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
